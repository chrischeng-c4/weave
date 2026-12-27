"""Temporary: can a connection to a port without a listener be a connection to
itself, and does safaridriver then fail? Runs only on a runner."""

import os, socket, subprocess, time

assert os.environ.get("CI") == "true"
subprocess.call("/usr/sbin/sysctl net.inet.tcp.randomize_ports "
                "net.inet.ip.portrange.first net.inet.ip.portrange.last "
                "net.inet.tcp.msl", shell=True)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def self_connect(port, limit):
    """Connects again and again, as the driver polls. Gives the socket that is
    connected to itself and the number of the try."""
    began = time.monotonic()
    for n in range(limit):
        if time.monotonic() - began > 120:
            return None, n
        s = socket.socket()
        try:
            s.connect(("127.0.0.1", port))
        except OSError:
            s.close()
            continue
        if s.getsockname() == s.getpeername():
            return s, n
        s.close()
    return None, limit


for round_ in range(5):
    port = free_port()
    s, n = self_connect(port, 200000)
    if s is None:
        print(f"RESULT self-connect to {port}: none in {n} tries", flush=True)
        continue
    print(f"RESULT self-connect to {port}: at try {n}", flush=True)
    # As the driver: it sends a request, reads, and drops the connection.
    s.sendall(b"GET /status HTTP/1.1\r\nhost: x\r\n\r\n")
    s.recv(1000)
    s.close()
    subprocess.call(f"/usr/sbin/netstat -an | grep -w '127.0.0.1.{port}'", shell=True)
    p = subprocess.Popen(["/usr/bin/safaridriver", "--port", str(port)],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    try:
        out = p.communicate(timeout=10)[0]
        print(f"RESULT   safaridriver then ended, status {p.returncode}, output {out!r}")
    except subprocess.TimeoutExpired:
        p.kill()
        print(f"RESULT   safaridriver then started, output {p.communicate()[0]!r}")
