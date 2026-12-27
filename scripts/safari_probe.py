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


SEND = """
const done = arguments[0];
fetch('/post', {method: 'POST', body: new FormData(document.getElementById('f'))})
  .then(a => done(a.status), e => done(String(e)));
"""


def main():
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}"
    driver = Driver(4480)
    session = Session(driver, driver.new_session(pageLoadStrategy="none")["sessionId"])

    read = """
const done = arguments[0];
const file = document.getElementById('file').files[0];
file.arrayBuffer().then(b => done(['read', b.byteLength]), e => done(['no read', String(e)]));
"""
    for parent in ("~", "~/Downloads", "~/Desktop", "~/Documents", "~/Public",
                   "/Users/Shared", "/private/var/tmp", os.getcwd()):
        folder = tempfile.mkdtemp(dir=os.path.expanduser(parent))
        os.chmod(folder, 0o755)
        path = os.path.join(folder, "photo.jpg")
        with open(path, "wb") as file:
            file.write(b"Z" * 1000)
        os.chmod(path, 0o644)
        session.load(url + "/")
        session.call("POST", f"/element/{session.find('#file')}/value", {"text": path})
        content = session.call("POST", "/execute/async", {"script": read, "args": []})
        posts = len(Handler.posts)
        status = session.call("POST", "/execute/async", {"script": SEND, "args": []})
        say(f"file in {parent}", [content, status, [n for _, n in Handler.posts[posts:]]])

    # A file that the page makes itself.
    session.load(url + "/")
    say("a file of the page", session.sync(
        "const data = new DataTransfer();"
        "data.items.add(new File([new Uint8Array(1000)], 'photo.jpg', {type: 'image/jpeg'}));"
        "const input = document.getElementById('file'); input.files = data.files;"
        "return [...input.files].map(f => [f.name, f.size])"))
    for way in ("fetch", "submit"):
        posts = len(Handler.posts)
        if way == "fetch":
            session.call("POST", "/execute/async", {"script": SEND, "args": []})
        else:
            session.call("POST", f"/element/{session.find('#send')}/click", {})
            time.sleep(3)
        say(f"a file of the page, {way}", [n for _, n in Handler.posts[posts:]])
    session.call("DELETE", "")
    driver.process.kill()


main()
