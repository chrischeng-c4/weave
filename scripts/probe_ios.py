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
    wanted = os.environ["PROBE_RUNTIME"]
    runtime = next(k for k in found if k.endswith("iOS-" + wanted))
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
    sh(f"xcrun simctl openurl {udid} http://127.0.0.1:9/")
    sh("open -a Simulator")
    # The first start of safaridriver on a runner was slow (25 to 28 s).
    warm = subprocess.Popen(["/usr/bin/safaridriver", "--port", "4556"])
    time.sleep(40)
    warm.terminate()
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
    start = time.time()
    while call("GET", "/status", port=port, limit=2)[0] != 200 and time.time() - start < 90:
        time.sleep(1)
    say("safaridriver", port, "ready after", round(time.time() - start, 1), "s, exit:", process.poll())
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


def state():
    return js("return {active: document.activeElement.id, value: window.f ? f.value : null, "
              "events: (window.log || []).map(e => e[0]).join(' ')}")


def finger(steps, kind="touch"):
    post("/actions", {"actions": [{"type": "pointer", "id": "finger", "parameters": {"pointerType": kind}, "actions": steps}]})


def down_at(selector):
    x, y = center(selector)
    return [{"type": "pointerMove", "duration": 0, "x": x, "y": y}, {"type": "pointerDown", "button": 0}]


UP = {"type": "pointerUp", "button": 0}
PAUSE = {"type": "pause", "duration": 100}


def release():
    status, value, took = call("DELETE", S + "/actions")
    say("release actions ->", status, took)


def click_command(selector="#b"):
    post(f"/element/{element(selector)}/click", {})


def with_release():
    click_command()
    release()


def split():
    finger(down_at("#b"))
    time.sleep(0.2)
    finger([UP])


def pause_after_up():
    finger(down_at("#b") + [PAUSE, UP, PAUSE])


def up_twice():
    click_command()
    finger([UP])


def thrice(name, tap):
    """Three taps on the same page. A working way gives three click events."""
    fresh()
    for number in (1, 2, 3):
        tap()
        time.sleep(1.5)
        show(f"{name}, after tap {number}", state())
    look(name.replace(" ", "-"))


def submitted():
    return [r for r in RECEIVED if r["method"] == "POST"][-1:]


def after_tap(name, tap):
    fresh()
    tap()
    release()
    time.sleep(1)
    show(f"{name}: after the tap", state())
    look(f"{name}-focused")
    keys("ab")
    time.sleep(1)
    show(f"{name}: after key actions", state())
    post(f"/element/{element('#f')}/value", {"text": "cd"})
    time.sleep(1)
    show(f"{name}: after element value", state())
    keys("\ue007")
    time.sleep(3)
    show(f"{name}: Enter posted", submitted())


def link_and_back():
    fresh()
    post(f"/element/{element('#a')}/click", {})
    release()
    time.sleep(3)
    show("link click then release: title", js("return document.title"))
    post("/back", {})
    time.sleep(3)
    show("back: title and pageshow", js("return [document.title, window.shows]"))


sh("mkdir -p /tmp/shots")
udid = boot()
sh(f"xcrun simctl openurl {udid} http://127.0.0.1:{PORT}/warm")
time.sleep(20)
process = driver(4555)


def session_of(label):
    global S
    for attempt in range(3):
        session = new_session({"safari:deviceUDID": udid}, limit=120)
        if session:
            S = f"/session/{session}"
            say("session for", label)
            return True
        time.sleep(3)
    diagnose()
    return False


def round_of(name, work):
    if session_of(name):
        fresh()
        step(name, work)
        call("DELETE", S)


sh("open -a Simulator")
time.sleep(20)
round_of("element click", lambda: after_tap("element click", lambda: post(f"/element/{element('#f')}/click", {})))
round_of("touch", lambda: after_tap("touch", lambda: finger(down_at("#f") + [UP])))
round_of("link", link_and_back)
sh("killall Simulator; defaults write com.apple.iphonesimulator ConnectHardwareKeyboard -bool false; open -a Simulator")
time.sleep(20)
round_of("no hardware keyboard", lambda: after_tap("no-hardware-keyboard", lambda: post(f"/element/{element('#f')}/click", {})))
process.terminate()
