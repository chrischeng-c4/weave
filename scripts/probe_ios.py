"""Throwaway measurement for issue 185: the suite in the iOS simulator.

`patch` changes the client of this checkout. `boot` prepares one runner.
`rounds` runs the suite several times. Nothing here retries a test, a session of
a test or a round. It is removed before any merge.
"""
import json
import os
import signal
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROUNDS = 4
# A round takes about 4 minutes. This ends one that hangs.
ROUND_LIMIT = 900
# How long the preparation waits for the first session.
READY_LIMIT = 600


def say(*text):
    print(*text, flush=True)


def runner_only():
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Only on a GitHub runner")


def patch():
    path = Path("crates/weave-browser-test/src/classic.rs")
    text = path.read_text()

    def put(old, new):
        nonlocal text
        assert text.count(old) == 1, old
        text = text.replace(old, new)

    put('"browserName": "safari",\n', '"browserName": "safari",\n'
        '"platformName": "iOS", "safari:useSimulator": true,\n'
        '"safari:deviceUDID": std::env::var("PROBE_UDID").unwrap(),\n')
    put("session: Duration::from_secs(60),", "session: Duration::from_secs(300),")
    # A tap ends only after the actions are released.
    put('self.post("/actions", &actions).await.map(drop)\n    }\n\n    /// Presses',
        'self.post("/actions", &actions).await?;\n'
        'let path = format!("{}/actions", self.session);\n'
        'http::command(&self.driver, "DELETE", &path, &Value::Null, self.limits.command)\n'
        '    .await.map(drop)\n    }\n\n    /// Presses')
    # Keys write no text there, so a script writes it.
    start = text.index("        if text.is_empty() {\n            return self.press")
    last = "        self.keys(keys.into_iter()).await\n"
    end = text.index(last, start) + len(last)
    text = text[:start] + '''        let script = "return arguments[0] === '' ? document.execCommand('delete') \\
                      : document.execCommand('insertText', false, arguments[0]);";
        let body = json!({ "script": script, "args": [text] });
        if self.post("/execute/sync", &body).await? == true {
            Ok(())
        } else {
            Err(format!("execCommand did not write {text:?}"))
        }
''' + text[end:]
    path.write_text(text)


def sh(command, limit=600):
    start = time.time()
    try:
        out = subprocess.run(command, shell=True, capture_output=True, text=True, timeout=limit)
        text, code = out.stdout + out.stderr, out.returncode
    except subprocess.TimeoutExpired:
        text, code = "TIMEOUT", -1
    say(f"$ {command}  [exit {code}, {time.time() - start:.1f} s]")
    say(text.rstrip()[-3000:])
    return text


def call(method, path, body=None, limit=30):
    request = urllib.request.Request(f"http://127.0.0.1:4556{path}", method=method,
                                     data=None if body is None else json.dumps(body).encode(),
                                     headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=limit) as answer:
            return answer.status, answer.read().decode()
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode()
    except Exception as error:
        return -1, repr(error)


def first_session(udid):
    """One attempt: a driver of its own, a session, and the end of both."""
    driver = subprocess.Popen(["/usr/bin/safaridriver", "--port", "4556"])
    try:
        start = time.time()
        while call("GET", "/status", limit=2)[0] != 200 and time.time() - start < 90:
            time.sleep(1)
        wanted = {"browserName": "safari", "platformName": "iOS", "safari:useSimulator": True,
                  "safari:deviceUDID": udid}
        status, text = call("POST", "/session", {"capabilities": {"alwaysMatch": wanted}}, 120)
        say(f"preparation: POST /session -> {status}: {text[:600]}")
        if status != 200:
            return False
        session = json.loads(text)["value"]["sessionId"]
        say("preparation: DELETE ->", call("DELETE", f"/session/{session}")[0])
        return True
    finally:
        driver.terminate()
        driver.wait(timeout=30)


def boot():
    data = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "devices", "available", "-j"]))
    found = {k: v for k, v in data["devices"].items() if k.endswith("iOS-26-5")}
    (runtime, devices), = found.items()
    phone = next(d for d in devices if d["name"].startswith("iPhone"))
    udid = phone["udid"]
    say("chosen", runtime, phone["name"], udid)
    sh(f"xcrun simctl boot {udid}")
    sh(f"xcrun simctl bootstatus {udid} -b")
    sh("open -a Simulator")
    start = time.time()
    while not first_session(udid):
        if time.time() - start > READY_LIMIT:
            raise SystemExit("PREPARATION FAILED: no first session")
        time.sleep(10)
    say(f"preparation: ready {time.time() - start:.0f} s after Simulator.app")
    with open(os.environ["GITHUB_ENV"], "a") as env:
        env.write(f"PROBE_UDID={udid}\n")


def rounds():
    shard = os.environ["PROBE_SHARD"]
    results = []
    for number in range(1, ROUNDS + 1):
        name = f"{shard}.{number}"
        log = Path(f"/tmp/round-{name}.log")
        start = time.time()
        with log.open("w") as out:
            process = subprocess.Popen(
                ["python3", "scripts/check-browser.py", "--browser", "safari"],
                stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
            try:
                code = process.wait(timeout=ROUND_LIMIT)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
                code = "hung"
        took = time.time() - start
        text = log.read_text(errors="replace")
        counts = [line for line in text.splitlines()
                  if line.startswith("test result:") and " 0 passed; 0 failed" not in line]
        result = "PASS" if code == 0 else "FAIL"
        line = f"ROUND {name} {result} exit={code} {took:.0f} s | {' | '.join(counts)}"
        say(line)
        results.append(line)
        if code != 0:
            say(f"----- output of round {name} -----")
            at = text.find("running 16 tests")
            say(text[at:] if at >= 0 else text[-20000:])
            say(f"----- end of round {name} -----")
            sh("ps -axo pid,etime,command | grep -E 'safaridriver|MobileSafari|webdriverd' | grep -v grep | cut -c1-200")
    say("SUMMARY")
    for line in results:
        say(line)
    if any(" FAIL " in line for line in results):
        raise SystemExit(1)


if __name__ == "__main__":
    mode = sys.argv[1]
    if mode == "patch":
        patch()
    else:
        runner_only()
        {"boot": boot, "rounds": rounds}[mode]()
