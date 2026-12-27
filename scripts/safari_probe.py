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


def main():
    say("system", shell("sw_vers -productVersion"))
    say("Safari", shell("defaults read /Applications/Safari.app/Contents/Info.plist "
                        "CFBundleShortVersionString"))
    say("safaridriver", shell("/usr/bin/safaridriver --version"))
    say("CI", os.environ.get("CI", ""))

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}"

    driver = Driver(4455)
    value = driver.new_session(webSocketUrl=True, pageLoadStrategy="none")
    if failed(value):
        say("session without --enable", value)
        say("sudo safaridriver --enable", shell("sudo /usr/bin/safaridriver --enable"))
        value = driver.new_session(webSocketUrl=True, pageLoadStrategy="none")
    else:
        say("session without --enable", "works")
    say("capabilities", value)
    session = Session(driver, value["sessionId"])
    processes("one session")

    def bidi():
        address = value["capabilities"].get("webSocketUrl")
        say("webSocketUrl", address)
        if isinstance(address, str):
            say("session.status", websocket_call(
                address, json.dumps({"id": 1, "method": "session.status", "params": {}})))

    def focus():
        session.load(url + "/")
        say("focus and visibility", session.sync(
            "return [document.hasFocus(), document.visibilityState, innerWidth, innerHeight]"))
        say("two animation frames", session.sync(
            "window.drawn = false; requestAnimationFrame(() => requestAnimationFrame("
            "() => window.drawn = true)); return true"))
        time.sleep(0.5)
        say("drawn after 0.5 s", session.sync("return window.drawn"))
        say("a promise in execute/sync", session.sync(
            "return new Promise(done => setTimeout(() => done(42), 300))"))
        say("a promise in execute/async", session.call("POST", "/execute/async", {
            "script": "const done = arguments[0]; setTimeout(() => done(43), 300)",
            "args": []}))
        say("undefined", session.sync("return undefined"))
        say("a thrown error", session.sync("throw new Error('mine')"))
        say("a rejected promise", session.sync("return Promise.reject(new Error('mine'))"))
        say("a syntax error", session.sync("return ("))
        say("an element", session.sync("return document.body"))
        say("indirect eval", session.sync("return (0, eval)(arguments[0])", "1 + 1"))

    def clicks():
        session.load(url + "/")
        session.seen()
        say("element click", session.call("POST", f"/element/{session.find('#b')}/click", {}))
        time.sleep(0.5)
        say("events of element click", session.seen())
        x, y = session.centre("#b")
        say("centre", [x, y])
        say("actions click with floats", session.pointer(x, y))
        time.sleep(0.5)
        say("events of actions click, floats", session.seen())
        say("actions click with integers", session.pointer(int(x), int(y)))
        time.sleep(0.5)
        say("events of actions click, integers", session.seen())
        say("release actions", session.call("DELETE", "/actions"))
        say("focus after click", session.sync("return document.activeElement.id"))

    def typing():
        for way in ("element", "actions"):
            session.load(url + "/")
            session.sync("t.value = 'old'; t.focus(); t.select()")
            session.seen()
            if way == "element":
                answer = session.call(
                    "POST", f"/element/{session.find('#t')}/value", {"text": "aé中"})
            else:
                answer = session.keys("aé中")
            say(f"type with {way}", answer)
            time.sleep(0.5)
            say(f"value after {way}", session.sync("return t.value"))
            say(f"events of {way} typing", session.seen())
            posts = len(Handler.posts)
            session.sync("window.__old = true; t.focus()")
            if way == "element":
                session.call("POST", f"/element/{session.find('#t')}/value", {"text": "\ue007"})
            else:
                session.keys("\ue007")
            time.sleep(1)
            say(f"Enter with {way} submits", len(Handler.posts) - posts)

    def files():
        session.load(url + "/")
        with tempfile.NamedTemporaryFile(suffix=".jpg", delete=False) as file:
            file.write(b"Z" * (10 * 1024 * 1024))
        element = session.find("#file")
        session.seen()
        say("send keys to a file input", session.call(
            "POST", f"/element/{element}/value", {"text": file.name}))
        time.sleep(0.5)
        say("chosen files", session.sync(
            "return [...document.getElementById('file').files].map(f => [f.name, f.size])"))
        say("events of choosing", session.seen())
        posts = len(Handler.posts)
        say("click send", session.call("POST", f"/element/{session.find('#send')}/click", {}))
        time.sleep(3)
        say("posted with the file", Handler.posts[posts:])
        session.load(url + "/")
        element = session.find("#file")
        session.call("POST", f"/element/{element}/value", {"text": file.name})
        say("clear a file input", session.call("POST", f"/element/{element}/clear", {}))
        say("files after clear", session.sync("return document.getElementById('file').files.length"))
        say("send keys of a missing file", session.call(
            "POST", f"/element/{element}/value", {"text": "/no/such/file"}))
        os.unlink(file.name)

    def loading():
        session.load(url + "/")
        session.sync("window.__old = true")
        start = time.time()
        say("go to a slow page", session.go(url + "/slow"))
        say("go returned after seconds", round(time.time() - start, 2))
        say("execute while loading", session.sync("return [!!window.__old, document.readyState]"))
        say("execute answered after seconds", round(time.time() - start, 2))
        time.sleep(5)
        say("reload", session.call("POST", "/refresh", {}))
        say("back to the start", session.go(url + "/"))
        time.sleep(1)

    def second_session():
        say("second session, same driver", driver.new_session())
        other = Driver(4456)
        value = other.new_session()
        say("second session, second driver", value)
        if not failed(value):
            processes("two sessions")
            other.call("DELETE", f"/session/{value['sessionId']}")
        other.process.kill()
        other.process.wait()
        say("first session still works", session.sync("return location.href"))

    for name, work in [("bidi", bidi), ("focus", focus), ("clicks", clicks), ("typing", typing),
                       ("files", files), ("loading", loading), ("second", second_session)]:
        step(name, work)

    say("delete session", session.call("DELETE", ""))
    time.sleep(3)
    processes("after delete session")
    say("command after delete", session.sync("return 1"))

    def killed(signal_name, port):
        def work():
            one = Driver(port)
            value = one.new_session()
            Session(one, value["sessionId"]).go(url + "/")
            processes(f"before {signal_name}")
            getattr(one.process, signal_name)()
            one.process.wait(timeout=30)
            time.sleep(5)
            processes(f"after {signal_name} of safaridriver")
            two = Driver(port + 1)
            value = two.new_session()
            say(f"session after {signal_name}", value if failed(value) else "works")
            if not failed(value):
                two.call("DELETE", f"/session/{value['sessionId']}")
            two.process.terminate()
            two.process.wait(timeout=30)
        return work

    driver.process.terminate()
    driver.process.wait(timeout=30)
    step("kill with SIGTERM", killed("terminate", 4460))
    step("kill with SIGKILL", killed("kill", 4470))
    time.sleep(3)
    processes("at the end")


main()
