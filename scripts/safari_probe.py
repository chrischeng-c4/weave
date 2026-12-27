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


# Does it answer before it ends, when only [::1] is taken?
ready = 0
for n in range(150):
    port = free_port()
    with socket.socket(socket.AF_INET6) as s:
        s.bind(("::1", port))
        s.listen()
        p, out, state, took = start(port)
        if state == "ready":
            ready += 1
            time.sleep(1)
            show(f"::1 held {n}: ready after {took:.2f}s, then status {p.poll()}, {text(out)!r}")
        stop(p)
show(f"::1 held: answered before it ended in {ready} of 150")
