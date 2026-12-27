"""Temporary: why safaridriver sometimes stops at start. Runs only on a runner."""

import http.client, json, os, signal, socket, subprocess, sys, tempfile, time

assert os.environ.get("CI") == "true"
DRIVER = "/usr/bin/safaridriver"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def command(port, method, path, body=None, limit=20):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=limit)
    try:
        c.request(method, path, None if body is None else json.dumps(body),
                  {"content-type": "application/json"})
        r = c.getresponse()
        return r.status, r.read().decode()
    finally:
        c.close()


def start(port):
    out = tempfile.TemporaryFile()
    p = subprocess.Popen([DRIVER, "--port", str(port)], stdin=subprocess.DEVNULL,
                         stdout=out, stderr=out, start_new_session=True)
    began = time.monotonic()
    while True:
        if p.poll() is not None:
            return p, out, "ended", time.monotonic() - began
        try:
            if command(port, "GET", "/status", limit=5)[0] == 200:
                return p, out, "ready", time.monotonic() - began
        except OSError:
            pass
        if time.monotonic() - began > 15:
            return p, out, "no answer", time.monotonic() - began
        time.sleep(0.05)


def text(out):
    out.seek(0)
    return out.read().decode(errors="replace").strip()


def stop(p):
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    p.wait()


def show(what):
    print("RESULT", what, flush=True)


def lsof(port):
    return subprocess.run(["/usr/sbin/lsof", "-nP", f"-iTCP:{port}"],
                          capture_output=True, text=True).stdout.strip()


def held(name, family, address, listen):
    port = free_port()
    with socket.socket(family) as s:
        s.bind((address, port))
        if listen:
            s.listen()
        p, out, state, took = start(port)
        time.sleep(0.5)
        show(f"held {name}: {state} after {took:.2f}s, status {p.poll()}, output {text(out)!r}")
        stop(p)


def held_by_client():
    """The port is the local port of a connection to somewhere else."""
    server = socket.create_server(("127.0.0.1", 0))
    port = free_port()
    client = socket.socket()
    client.bind(("127.0.0.1", port))
    client.connect(server.getsockname())
    p, out, state, took = start(port)
    time.sleep(0.5)
    show(f"held by a client: {state} after {took:.2f}s, status {p.poll()}, output {text(out)!r}")
    stop(p)
    client.close()
    server.close()


for round_ in range(3):
    held("127.0.0.1 listening", socket.AF_INET, "127.0.0.1", True)
    held("127.0.0.1 bound", socket.AF_INET, "127.0.0.1", False)
    held("::1 listening", socket.AF_INET6, "::1", True)
    held("::1 bound", socket.AF_INET6, "::1", False)
    held_by_client()


def loop(name, count, session, deadline):
    bad = 0
    done = 0
    for n in range(count):
        if time.monotonic() > deadline:
            break
        port = free_port()
        before = lsof(port)
        p, out, state, took = start(port)
        problem = None
        if state != "ready":
            problem = f"{state}, status {p.poll()}"
        elif session:
            try:
                status, body = command(port, "POST", "/session", {"capabilities": {
                    "alwaysMatch": {"browserName": "safari", "pageLoadStrategy": "normal"}}}, 60)
                if status != 200:
                    problem = f"session {status}: {body[:300]}"
                else:
                    command(port, "DELETE", "/session/" + json.loads(body)["value"]["sessionId"])
            except (OSError, http.client.HTTPException) as error:
                time.sleep(0.5)
                problem = f"session: {error!r}, status {p.poll()}"
        done += 1
        if problem:
            bad += 1
            show(f"{name} {n}: port {port}, {took:.2f}s, {problem}, output {text(out)!r}, "
                 f"lsof before {before!r} now {lsof(port)!r}")
        # As the guard does it: the group of the driver, then the Safari.
        stop(p)
        subprocess.run(["/usr/bin/pkill", "-KILL", "-f", "MacOS/Safari .*--automation"])
    show(f"{name}: {bad} failures in {done}")


loop("start only", 400, False, time.monotonic() + 300)
loop("with a session", 300, True, time.monotonic() + 900)
subprocess.run("ls -l $HOME/Library/Logs/DiagnosticReports", shell=True)
