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
  addEventListener(t, e => log.push([t, e.isTrusted, e.key || e.pointerType || e.inputType || "", e.target.id || "", Math.round(performance.now())]), true);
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



def keys(text):
    actions = [a for k in text for a in ({"type": "keyDown", "value": k}, {"type": "keyUp", "value": k})]
    post("/actions", {"actions": [{"type": "key", "id": "keyboard", "actions": actions}]})


def look(name):
    sh(f"xcrun simctl io {udid} screenshot /tmp/shots/{name}.png")


def fresh():
    post("/url", {"url": f"http://127.0.0.1:{PORT}/"})
    time.sleep(2)


def pointer(kind, x, y, pause=0):
    steps = [{"type": "pointerMove", "duration": 0, "x": x, "y": y}, {"type": "pointerDown", "button": 0}]
    if pause:
        steps.append({"type": "pause", "duration": pause})
    steps.append({"type": "pointerUp", "button": 0})
    post("/actions", {"actions": [{"type": "pointer", "id": kind, "parameters": {"pointerType": kind}, "actions": steps}]})


def seen(label):
    for wait in (1, 5):
        time.sleep(wait)
        show(f"{label}, {wait} s more", js("return [document.title, document.activeElement.id, window.f ? f.value : null, window.log]"))


def button(label, tap):
    fresh()
    tap()
    seen(label)


def clicks():
    button("element click", lambda: post(f"/element/{element('#b')}/click", {}))
    look("after-element-click")
    for kind in ("mouse", "touch"):
        for pause in (0, 200):
            button(f"{kind} actions, pause {pause}", lambda: pointer(kind, *center("#b"), pause))
    button("two element clicks", lambda: [post(f"/element/{element('#b')}/click", {}) for _ in range(2)])
    button("element click on the link", lambda: post(f"/element/{element('#a')}/click", {}))


def typing():
    fresh()
    post(f"/element/{element('#f')}/value", {"text": "cd"})
    seen("element value on a field without focus")
    look("after-element-value")
    keys("ab")
    seen("key actions after it")
    fresh()
    js("f.focus()")
    seen("focus() in a script")
    keys("Xy")
    seen("key actions after focus()")


def driver_clear():
    fresh()
    post(f"/element/{element('#f')}/value", {"text": "cd"})
    post(f"/element/{element('#f')}/clear", {})
    seen("clear")


sh("mkdir -p /tmp/shots")
udid = boot()
look("booted")
sh(f"xcrun simctl openurl {udid} http://127.0.0.1:{PORT}/warm")
time.sleep(20)
show("warm-up reached the server", RECEIVED)
look("warm")
process = driver(4555)
for round_ in ("without Simulator.app", "with Simulator.app"):
    say(f"############ {round_}")
    if round_ == "with Simulator.app":
        sh("open -a Simulator")
        time.sleep(20)
    session = None
    for attempt in range(3):
        session = new_session({"safari:deviceUDID": udid}, limit=120)
        if session:
            break
        time.sleep(3)
    if not session:
        diagnose()
        continue
    S = f"/session/{session}"
    fresh()
    look("session")
    for name, work in [("clicks", clicks), ("typing", typing), ("clear", driver_clear)]:
        step(name, work)
    call("DELETE", S)
process.terminate()
