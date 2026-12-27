"""Throwaway probe for issue 185: safaridriver and the iOS simulator. Runner only."""
import json
import os
import socket
import subprocess
import sys
import threading
import time
import traceback
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

if os.environ.get("GITHUB_ACTIONS") != "true":
    raise SystemExit("Only on a GitHub runner")


def say(*text):
    print(*text, flush=True)


def sh(command, limit=600):
    start = time.time()
    try:
        out = subprocess.run(command, shell=True, capture_output=True, text=True, timeout=limit)
        text, code = out.stdout + out.stderr, out.returncode
    except subprocess.TimeoutExpired:
        text, code = "TIMEOUT", -1
    say(f"$ {command}  [exit {code}, {time.time() - start:.1f} s]")
    say(text.rstrip())
    return text


def devices():
    data = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "devices", "available", "-j"]))
    return {k: v for k, v in data["devices"].items() if "iOS" in k and v}


def chosen():
    """An iPhone of the newest iOS runtime."""
    found = devices()
    runtime = max(found, key=lambda k: [int(x) for x in k.split("iOS-")[1].split("-")])
    phone = next(d for d in found[runtime] if d["name"].startswith("iPhone"))
    say("chosen", runtime, phone["name"], phone["udid"])
    return phone["udid"]


def boot():
    udid = chosen()
    sh(f"xcrun simctl boot {udid}")
    sh(f"xcrun simctl bootstatus {udid} -b")
    return udid


if sys.argv[1:] == ["boot"]:
    udid = boot()
    with open(os.environ["GITHUB_ENV"], "a") as env:
        env.write(f"PROBE_UDID={udid}\n")
    raise SystemExit

# --- The server under test ---
RECEIVED = []
PAGE = """<!doctype html><meta name=viewport content="width=device-width">
<title>probe</title>
<button id=b style="height:48px">press</button>
<form method=post action=/submit><input id=f name=m style="height:48px"></form>
<input type=file id=file>
<a id=a href=/other style="display:block;height:48px">other</a>
<script>
window.log = [];
for (const t of ["pointerdown","mousedown","mouseup","click","touchstart","touchend","keydown",
                 "beforeinput","input","keyup","compositionstart"])
  addEventListener(t, e => log.push([t, e.isTrusted, e.key || e.pointerType || e.inputType || ""]), true);
window.shows = [];
addEventListener("pageshow", e => shows.push(e.persisted));
if (location.search === "?stream") window.source = new EventSource("/events");
</script>"""


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, body, headers=(), kind="text/html; charset=utf-8"):
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        for header in headers:
            self.send_header("Set-Cookie", header)
        self.end_headers()
        self.wfile.write(data)

    def note(self, body=b""):
        RECEIVED.append({"method": self.command, "path": self.path, "host": self.headers.get("Host"),
                         "cookie": self.headers.get("Cookie"), "body": body.decode("utf-8", "replace")[:200]})

    def do_GET(self):
        self.note()
        if self.path == "/events":
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            try:
                while True:
                    self.wfile.write(b"data: 1\n\n")
                    self.wfile.flush()
                    time.sleep(1)
            except OSError:
                return
        cookies = ()
        if self.path == "/set":
            cookies = ("secure=1; Secure; Path=/", "__Host-s=1; Secure; Path=/; SameSite=Lax",
                       "plain=1; Path=/", "__Host-h=1; Secure; HttpOnly; Path=/")
        self.reply("<!doctype html><title>other</title>other" if self.path == "/other" else PAGE, cookies)

    def do_POST(self):
        self.note(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        self.reply("<!doctype html><title>sent</title>sent")


class Six(ThreadingHTTPServer):
    address_family = socket.AF_INET6


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
PORT = server.server_address[1]
for s in (server, Six(("::1", PORT), Handler)):
    threading.Thread(target=s.serve_forever, daemon=True).start()


# --- The driver ---
def driver(port):
    log = open(f"/tmp/driver-{port}.log", "w")
    process = subprocess.Popen(["/usr/bin/safaridriver", "--port", str(port), "--diagnose"],
                               stdout=log, stderr=log)
    time.sleep(2)
    say("safaridriver", port, "exit:", process.poll())
    return process


def call(method, path, body=None, port=4555, limit=30):
    start = time.time()
    request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", method=method,
                                     data=None if body is None else json.dumps(body).encode(),
                                     headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=limit) as answer:
            status, text = answer.status, answer.read().decode()
    except urllib.error.HTTPError as error:
        status, text = error.code, error.read().decode()
    except Exception as error:
        status, text = -1, repr(error)
    try:
        value = json.loads(text)["value"]
    except Exception:
        value = text
    return status, value, round(time.time() - start, 2)


def new_session(extra, port=4555, limit=300):
    wanted = {"browserName": "safari", "platformName": "iOS", "safari:useSimulator": True,
              "pageLoadStrategy": "normal", **extra}
    status, value, took = call("POST", "/session", {"capabilities": {"alwaysMatch": wanted}}, port, limit)
    say(f"POST /session {json.dumps(extra)} -> {status} in {took} s:", json.dumps(value)[:3000])
    return value.get("sessionId") if status == 200 else None


def processes(when):
    say(f"--- processes {when}")
    sh("ps -axo pid,ppid,etime,command | grep -E 'safaridriver|Simulator|launchd_sim|MobileSafari|webdriverd|SafariViewService' | grep -v grep | cut -c1-260")
    sh("xcrun simctl list devices booted")


def diagnose():
    sh("ls -lt ~/Library/Logs/com.apple.WebDriver/ | head")
    sh("f=$(ls -t ~/Library/Logs/com.apple.WebDriver/* | head -1); tail -c 6000 \"$f\"")
    sh("cat /tmp/driver-4555.log | tail -40")


sh("sw_vers; xcodebuild -version; xcode-select -p; uname -m")
sh("/usr/bin/safaridriver --version")
sh("xcrun simctl list runtimes")
for runtime, found in devices().items():
    say(runtime, [d["name"] for d in found])
processes("before anything")

process = driver(4555)
say("=== 1. no boot, no device named")
first = new_session({})
if first:
    processes("with the first session")
    call("DELETE", f"/session/{first}")
    processes("after its DELETE")
else:
    diagnose()

sh("xcrun simctl shutdown all")
say("=== 2. booted with simctl, device named by UDID")
start = time.time()
udid = boot()
say(f"boot to usable: {time.time() - start:.1f} s")
session = new_session({"safari:deviceUDID": udid})
if not session:
    diagnose()
    say("=== 3. with Simulator.app open")
    sh("open -a Simulator")
    time.sleep(20)
    session = new_session({"safari:deviceUDID": udid})
if not session:
    diagnose()
    say("=== 4. device type only")
    session = new_session({"safari:deviceType": "iPhone"})
if not session:
    diagnose()
    say("NO SESSION")
    raise SystemExit

S = f"/session/{session}"


def post(command, body):
    status, value, took = call("POST", S + command, body)
    if status != 200:
        say(command, "->", status, json.dumps(value)[:600], took)
    return value


def js(script):
    return post("/execute/sync", {"script": script, "args": []})


def show(label, value):
    say(label, "=", json.dumps(value, ensure_ascii=False)[:900])


def element(selector):
    value = post("/element", {"using": "css selector", "value": selector})
    return value["element-6066-11e4-a52e-4f735466cecf"]


def center(selector):
    return js(f"const r=document.querySelector('{selector}').getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]")


def step(name, work):
    say(f"=== {name}")
    try:
        work()
    except Exception:
        say(traceback.format_exc())


def connect():
    for host in ("127.0.0.1", "localhost"):
        post("/url", {"url": f"http://{host}:{PORT}/"})
        show(host, js("return [location.href, document.title]"))
    show("server got", RECEIVED)


def state():
    show("state", js("return [navigator.userAgent, innerWidth, innerHeight, devicePixelRatio, document.hasFocus(), document.visibilityState, navigator.maxTouchPoints]"))
    show("two rAF", js("return new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(true))))"))


def clicks():
    for name in ("element", "mouse", "touch"):
        js("log.length=0; document.activeElement.blur()")
        if name == "element":
            post(f"/element/{element('#b')}/click", {})
        else:
            x, y = center("#b")
            post("/actions", {"actions": [{"type": "pointer", "id": name, "parameters": {"pointerType": name}, "actions": [
                {"type": "pointerMove", "duration": 0, "x": x, "y": y},
                {"type": "pointerDown", "button": 0}, {"type": "pointerUp", "button": 0}]}]})
        time.sleep(0.5)
        show(f"click by {name}", js("return [log, document.activeElement.id]"))


def keys(text):
    actions = [a for k in text for a in ({"type": "keyDown", "value": k}, {"type": "keyUp", "value": k})]
    post("/actions", {"actions": [{"type": "key", "id": "keyboard", "actions": actions}]})


def typing():
    x, y = center("#f")
    post("/actions", {"actions": [{"type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": [
        {"type": "pointerMove", "duration": 0, "x": x, "y": y},
        {"type": "pointerDown", "button": 0}, {"type": "pointerUp", "button": 0}]}]})
    show("focus after click in field", js("return [document.activeElement.id, innerHeight, visualViewport.height]"))
    js("log.length=0")
    keys("aé中")
    show("key actions", js("return [f.value, log]"))
    js("f.select()")
    keys("z")
    show("replace selection", js("return f.value"))
    post(f"/element/{element('#f')}/value", {"text": "cd"})
    show("element value", js("return f.value"))
    before = len(RECEIVED)
    keys("\ue007")
    time.sleep(2)
    show("after Enter", [js("return document.title"), RECEIVED[before:]])


def back():
    for query in ("", "?stream"):
        post("/url", {"url": f"http://127.0.0.1:{PORT}/{query}"})
        time.sleep(1)
        js("window.mark = 1")
        post(f"/element/{element('#a')}/click", {})
        time.sleep(2)
        show("on other", js("return document.title"))
        post("/back", {})
        time.sleep(2)
        show(f"back {query}", js("return [location.href, window.mark || null, window.shows, window.source ? source.readyState : null]"))


def cookies():
    for host in ("127.0.0.1", "localhost"):
        post("/url", {"url": f"http://{host}:{PORT}/set"})
        post("/url", {"url": f"http://{host}:{PORT}/echo"})
        show(f"{host} sent", RECEIVED[-1]["cookie"])
        show(f"{host} document.cookie", js("return document.cookie"))


def file():
    post("/url", {"url": f"http://127.0.0.1:{PORT}/"})
    path = Path("probe.txt").resolve()
    path.write_text("hello")
    post(f"/element/{element('#file')}/value", {"text": str(path)})
    show("file", js("const f=document.querySelector('#file').files[0]; return f ? f.text().then(t=>[f.name,f.size,t], e=>[f.name,f.size,String(e)]) : null"))


def second():
    show("second session, same driver", new_session({"safari:deviceUDID": udid}, limit=90))
    other = driver(4556)
    extra = new_session({"safari:deviceUDID": udid}, port=4556, limit=90)
    show("second session, second driver", extra)
    if extra:
        call("DELETE", f"/session/{extra}", port=4556)
    other.kill()
    show("first still answers", js("return 1"))


for name, work in [("connect", connect), ("state", state), ("clicks", clicks), ("typing", typing),
                   ("back", back), ("cookies", cookies), ("file", file), ("second session", second)]:
    step(name, work)

processes("with the session")
js(f"document.cookie = 'left=1; max-age=600'")
show("DELETE", call("DELETE", S)[:2])
time.sleep(3)
processes("after DELETE")

say("=== later sessions, and what stays between them")
for i in range(5):
    again = new_session({"safari:deviceUDID": udid}, limit=120)
    if not again:
        diagnose()
        break
    S = f"/session/{again}"
    post("/url", {"url": f"http://127.0.0.1:{PORT}/"})
    show("cookie of the session before", js("return document.cookie"))
    js("document.cookie = 'left=1; max-age=600'")
    show("DELETE", call("DELETE", S)[2])

process.terminate()
time.sleep(3)
processes("after safaridriver was stopped")
