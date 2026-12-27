#!/usr/bin/env python3
"""Temporary (issue 184): asks Safari and safaridriver of a CI runner what they
can do. It refuses to run outside CI, because it opens a Safari window."""
import base64
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

if not os.environ.get("GITHUB_ACTIONS"):
    sys.exit("only on a runner")

ELEMENT = "element-6066-11e4-a52e-4f735466cecf"

PAGE = b"""<!doctype html><meta charset=utf-8><link rel=icon href="data:,"><body>
<button id=b>Button</button>
<form id=f method=post action=/post enctype=multipart/form-data>
<input id=t name=t><input id=file type=file name=file><button id=send>Send</button></form>
<a id=next href=/next>next</a>
<script>
window.seen = [];
for (const type of ['pointerdown','mousedown','mouseup','click','keydown','keypress',
    'beforeinput','input','keyup','change','submit','focus']) {
  document.addEventListener(type, e => seen.push(
    [type, e.target.id, e.isTrusted, e.key || e.inputType || ''].join(':')), true);
}
</script>"""


class Handler(BaseHTTPRequestHandler):
    posts = []

    def log_message(self, *_):
        pass

    def answer(self, body):
        self.send_response(200)
        self.send_header("content-type", "text/html")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path.startswith("/slow"):
            time.sleep(4)
        self.answer(PAGE)

    def do_POST(self):
        body = self.rfile.read(int(self.headers["content-length"]))
        Handler.posts.append((self.headers["content-type"], len(body)))
        self.answer(PAGE + b"<p id=posted>posted</p>")


def say(key, value):
    print(f"RESULT {key}: {value if isinstance(value, str) else json.dumps(value)}", flush=True)


def shell(command):
    done = subprocess.run(command, shell=True, capture_output=True, text=True, timeout=60)
    return f"exit {done.returncode}: {(done.stdout + done.stderr).strip()}"


def processes(label):
    listed = subprocess.check_output(["ps", "-A", "-o", "pid=,ppid=,pgid=,command="], text=True)
    print(f"--- processes: {label}")
    for line in listed.splitlines():
        if "safari" in line.lower() and "safari_probe" not in line:
            print("   ", line[:200])
    print("---", flush=True)


class Driver:
    def __init__(self, port):
        self.base = f"http://127.0.0.1:{port}"
        self.process = subprocess.Popen(["/usr/bin/safaridriver", "-p", str(port)])
        for _ in range(100):
            try:
                say("status", self.call("GET", "/status"))
                return
            except OSError:
                time.sleep(0.1)
        raise SystemExit("safaridriver did not start")

    def call(self, method, path, body=None, timeout=90):
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(
            self.base + path, data=data, method=method,
            headers={"content-type": "application/json"},
        )
        try:
            with urllib.request.urlopen(request, timeout=timeout) as answer:
                return json.load(answer)["value"]
        except urllib.error.HTTPError as error:
            return {"HTTP": error.code, **json.load(error).get("value", {})}

    def new_session(self, **more):
        capabilities = {"browserName": "safari", **more}
        start = time.time()
        value = self.call("POST", "/session", {"capabilities": {"alwaysMatch": capabilities}})
        say("new session seconds", round(time.time() - start, 2))
        return value


def failed(value):
    return isinstance(value, dict) and "HTTP" in value


class Session:
    def __init__(self, driver, ident):
        self.driver, self.base = driver, f"/session/{ident}"

    def call(self, method, path, body=None):
        return self.driver.call(method, self.base + path, body)

    def sync(self, script, *args):
        return self.call("POST", "/execute/sync", {"script": script, "args": list(args)})

    def find(self, selector):
        value = self.call("POST", "/element", {"using": "css selector", "value": selector})
        return value if failed(value) else value[ELEMENT]

    def go(self, url):
        return self.call("POST", "/url", {"url": url})

    def load(self, url):
        self.sync("window.__old = true")
        self.go(url)
        for _ in range(100):
            if self.sync("return !window.__old && document.readyState === 'complete'") is True:
                return
            time.sleep(0.1)
        say("load", "did not finish")

    def seen(self):
        value = self.sync("const s = window.seen; window.seen = []; return s")
        return value

    def centre(self, selector):
        return self.sync(
            "const r = document.querySelector(arguments[0]).getBoundingClientRect();"
            "return [r.x + r.width / 2, r.y + r.height / 2]", selector)

    def pointer(self, x, y):
        return self.call("POST", "/actions", {"actions": [{
            "type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"},
            "actions": [
                {"type": "pointerMove", "duration": 0, "x": x, "y": y},
                {"type": "pointerDown", "button": 0},
                {"type": "pointerUp", "button": 0},
            ]}]})

    def keys(self, text):
        actions = []
        for key in text:
            actions += [{"type": "keyDown", "value": key}, {"type": "keyUp", "value": key}]
        return self.call("POST", "/actions", {"actions": [
            {"type": "key", "id": "keyboard", "actions": actions}]})


def websocket_call(url, message):
    """One text message and its answer, with a plain socket."""
    rest = url.split("://", 1)[1]
    host, _, path = rest.partition("/")
    name, _, port = host.rpartition(":")
    with socket.create_connection((name.strip("[]"), int(port)), timeout=20) as s:
        key = base64.b64encode(os.urandom(16)).decode()
        s.sendall((f"GET /{path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\n"
                   f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
                   "Sec-WebSocket-Version: 13\r\n\r\n").encode())
        head = b""
        while b"\r\n\r\n" not in head:
            part = s.recv(1)
            if not part:
                return f"closed during the handshake: {head!r}"
            head += part
        if b" 101 " not in head.split(b"\r\n")[0]:
            return f"no upgrade: {head!r}"
        data, mask = message.encode(), os.urandom(4)
        assert len(data) < 126
        s.sendall(bytes([0x81, 0x80 | len(data)]) + mask
                  + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))
        first = s.recv(2)
        length = first[1] & 0x7F
        if length == 126:
            length = struct.unpack(">H", s.recv(2))[0]
        body = b""
        while len(body) < length:
            body += s.recv(length - len(body))
        return body.decode(errors="replace")


def step(name, work):
    print(f"=== {name}", flush=True)
    try:
        work()
    except Exception:
        say(f"{name} failed", traceback.format_exc())


import struct as st
import zlib

CLOCK = """(() => {
    const start = Date.now();
    const origin = Math.floor(performance.now());
    let passed = 0;
    Date.now = () => start + passed;
    Object.defineProperty(performance, 'now', { configurable: true, value: () => origin + passed });
    const timers = new Map();
    let id = 1e9;
    const later = window.setTimeout.bind(window);
    const cancel = window.clearTimeout.bind(window);
    window.setTimeout = (run, delay, ...rest) => {
        if (!(delay > 0)) return later(run, delay, ...rest);
        timers.set(++id, { at: passed + Number(delay), delay: Number(delay), run, rest });
        return id;
    };
    window.clearTimeout = (which) => { if (!timers.delete(which)) cancel(which); };
    const real = Object.getOwnPropertyDescriptor(Document.prototype, 'visibilityState');
    let shown = null;
    Object.defineProperty(Document.prototype, 'visibilityState', {
        configurable: true,
        get() { return shown ?? real.get.call(this); },
    });
    window.__clock = {
        advance(ms) {
            const end = passed + ms;
            for (;;) {
                const due = [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
                if (!due) break;
                timers.delete(due[0]);
                // After a sleep a timer is late: the time does not go back.
                passed = Math.max(passed, due[1].at);
                due[1].run(...due[1].rest);
            }
            passed = end;
        },
        sleep(ms) { passed += ms; },
        visibility(value) { shown = value; document.dispatchEvent(new Event('visibilitychange')); },
        delays() { return [...timers.values()].map((t) => t.delay); },
        timers() { return timers.size; },
    };
})();"""
READ = """(window.found = null,
(async () => {
    const link = document.querySelector('link[rel=manifest]');
    const answer = await fetch(link.href);
    const manifest = await answer.json();
    const apple = document.querySelector('link[rel=apple-touch-icon]').getAttribute('href');
    const images = [...manifest.icons, { src: apple, sizes: '180x180', purpose: 'apple' }];
    const icons = [];
    for (const icon of images) {
        const image = new Image();
        image.src = icon.src;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.naturalWidth;
        canvas.height = image.naturalHeight;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
        const corner = data.slice(0, 4).join();
        let reach = 0;
        for (let y = 0; y < canvas.height; y++) {
            for (let x = 0; x < canvas.width; x++) {
                const at = (y * canvas.width + x) * 4;
                if (data.slice(at, at + 4).join() !== corner) {
                    const far = Math.hypot(x - canvas.width / 2, y - canvas.height / 2);
                    reach = Math.max(reach, far / canvas.width);
                }
            }
        }
        icons.push({
            declared: icon.sizes,
            size: `${image.naturalWidth}x${image.naturalHeight}`,
            purpose: icon.purpose ?? 'any',
            corner,
            reach,
        });
    }
    window.found = {
        type: answer.headers.get('content-type'),
        name: manifest.name,
        display: manifest.display,
        theme: document.querySelector('meta[name=theme-color]')?.content,
        icons,
    };
})().catch(problem => window.found = { problem: String(problem) }),
null)"""


def png(n):
    raw = b"".join(b"\x00" + bytes((15, 107, 79, 255)) * n for _ in range(n))
    def chunk(kind, data):
        return st.pack(">I", len(data)) + kind + data + st.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", st.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


class More(BaseHTTPRequestHandler):
    cookies = []
    sets = ""

    def log_message(self, *_):
        pass

    def send(self, body, kind="text/html", status=200, headers=()):
        self.send_response(status)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(body)))
        for name, value in headers:
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/clock.js":
            return self.send(CLOCK.encode(), "text/javascript")
        if path == "/manifest.webmanifest":
            manifest = {"name": "Qualify", "display": "standalone", "icons": [
                {"src": "/icon.png", "sizes": "192x192"}]}
            return self.send(json.dumps(manifest).encode(), "application/manifest+json")
        if path == "/icon.png":
            return self.send(png(192), "image/png")
        if path == "/read":
            More.cookies.append(self.headers.get("cookie"))
            return self.send(b"<!doctype html><link rel=icon href=\"data:,\">read")
        head = b"<!doctype html><link rel=icon href=\"data:,\">"
        if path == "/clock":
            return self.send(head + b"<script src=/clock.js></script>")
        if path == "/manifest":
            return self.send(head + b"<link rel=manifest href=/manifest.webmanifest>"
                             b"<link rel=apple-touch-icon href=/icon.png>")
        self.send(head + b"<form method=post action=/set><button id=b>Set</button></form>")

    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"]))
        self.send(b"", status=303, headers=[("location", "/read"), ("set-cookie", More.sets)])


def main():
    server = ThreadingHTTPServer(("127.0.0.1", 0), More)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    ip = f"http://127.0.0.1:{server.server_port}"
    local = f"http://localhost:{server.server_port}"
    driver = Driver(4490)
    session = Session(driver, driver.new_session(pageLoadStrategy="none")["sessionId"])

    for name, value in (
        ("__Host- Secure", "__Host-a=1; Path=/; Secure; HttpOnly; SameSite=Lax"),
        ("Secure", "b=1; Path=/; Secure; HttpOnly; SameSite=Lax"),
        ("plain", "c=1; Path=/; HttpOnly; SameSite=Lax"),
        ("__Host- Secure, no SameSite", "__Host-d=1; Path=/; Secure"),
    ):
        for host in (ip, local):
            More.sets = value
            More.cookies.clear()
            session.call("DELETE", "/cookie")
            session.load(host + "/")
            session.call("POST", f"/element/{session.find('#b')}/click", {})
            time.sleep(2)
            say(f"cookie {name} on {host.split('/')[2].split(':')[0]}, after the redirect",
                More.cookies[:])
            More.cookies.clear()
            session.load(host + "/read")
            say("  on a later load", More.cookies[:])
            say("  cookies of the driver", session.call("GET", "/cookie"))

    print("=== clock", flush=True)
    session.load(ip + "/clock")
    say("delays before", session.sync("return window.__clock.delays()"))
    say("delays again", session.sync("return window.__clock.delays()"))
    say("a promise, delays", session.sync(
        "return new Promise(d => d(window.__clock.delays()))"))
    start = time.time()
    say("advance", session.sync("return window.__clock.advance(300000)"))
    say("advance seconds", round(time.time() - start, 2))
    session.load(ip + "/clock")
    say("advance, not as the last step", session.sync(
        "window.__clock.advance(300000); return 1"))
    session.load(ip + "/clock")
    say("advance later", session.sync(
        "queueMicrotask(() => window.__clock.advance(300000)); return 2"))
    session.load(ip + "/clock")
    say("who calls setTimeout", session.sync(
        "const seen = []; const fake = window.setTimeout;"
        "window.setTimeout = (f, d, ...r) => { seen.push([d, String(new Error().stack).slice(0, 300)]);"
        " return fake(f, d, ...r); }; window.__seen = seen; return 1"))
    say("seen at the next command", session.sync("return window.__seen"))

    print("=== manifest", flush=True)
    session.load(ip + "/manifest")
    steps = {
        "decode": "const i = new Image(); i.src = '/icon.png'; return i.decode().then(() => [i.naturalWidth], e => String(e))",
        "decode in the page": "const i = new Image(); i.src = '/icon.png'; document.body.append(i); return i.decode().then(() => [i.naturalWidth], e => String(e))",
        "onload": "const i = new Image(); i.src = '/icon.png'; return new Promise(d => { i.onload = () => { const c = document.createElement('canvas'); c.width = 192; c.height = 192; const x = c.getContext('2d'); x.drawImage(i, 0, 0); d([...x.getImageData(0, 0, 1, 1).data]) }; i.onerror = () => d('error') })",
    }
    for name, script in steps.items():
        say(name, session.sync(script))
    say("the whole read", session.sync("return (\n" + READ + "\n);"))
    time.sleep(3)
    say("found", session.sync("return window.found"))
    session.call("DELETE", "")
    driver.process.kill()
    driver.process.wait()
    subprocess.run(["pkill", "-KILL", "-f", "MacOS/Safari .*--automation"])

    print("=== sessions in a row", flush=True)
    for wait in (False, True):
        for round_ in range(6):
            driver = Driver(4500 + round_ + 10 * wait)
            value = driver.new_session(pageLoadStrategy="none")
            say(f"wait={wait} round {round_}", value if failed(value) else "works")
            if not failed(value):
                driver.call("DELETE", f"/session/{value['sessionId']}")
            driver.process.kill()
            driver.process.wait()
            subprocess.run(["pkill", "-KILL", "-f", "MacOS/Safari .*--automation"])
            if wait:
                start = time.time()
                while subprocess.run(["pgrep", "-f", "MacOS/Safari .*--automation"],
                                     capture_output=True).returncode == 0:
                    time.sleep(0.05)
                say("  gone after seconds", round(time.time() - start, 2))


main()
