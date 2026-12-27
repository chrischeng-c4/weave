#!/usr/bin/env python3
"""Temporary: starts safaridriver with --diagnose for the test driver, and says
all about the port when it ends by itself. Runs only on a runner."""

import glob, os, socket, subprocess, sys, time

assert os.environ.get("CI") == "true"
port = int(sys.argv[sys.argv.index("--port") + 1])
with open("/tmp/safari-starts", "a") as starts:
    starts.write(f"{port}\n")

# For the check of the pipes: take the port before safaridriver does.
hold = os.environ.get("HOLD")
if hold:
    family = socket.AF_INET6 if hold == "::1" else socket.AF_INET
    held = socket.socket(family)
    held.bind((hold, port))
    held.listen()

began = time.monotonic()
status = subprocess.call(["/usr/bin/safaridriver", "--diagnose", "--port", str(port)])


def run(command):
    print("$", command, flush=True)
    subprocess.call(command, shell=True, stderr=subprocess.STDOUT)


print(f"DIAG safaridriver ended: status {status}, port {port}, after "
      f"{time.monotonic() - began:.2f}s, at {time.strftime('%T')}", flush=True)
run(f"/usr/sbin/lsof -nP -iTCP:{port}")
run(f"/usr/sbin/netstat -an | grep -w '[0-9.:a-f]*[.]{port}'")
run("/usr/sbin/sysctl net.inet.tcp.randomize_ports net.inet.ip.portrange.first "
    "net.inet.ip.portrange.hifirst net.inet.tcp.msl")
logs = sorted(glob.glob(os.path.expanduser("~/Library/Logs/com.apple.WebDriver/*")),
              key=os.path.getmtime)
for log in logs[-1:]:
    run(f"tail -n 60 '{log}' | cut -c1-300")
run("ps -axo pid,ppid,etime,stat,command | grep -i 'safari\\|webdriver' | grep -v grep | cut -c1-200")
run("log show --last 20s --style compact --predicate 'process == \"safaridriver\" "
    "OR eventMessage CONTAINS \"safaridriver\"' | grep -v ' Df ' | head -80 | cut -c1-300")
run("ls -lT ~/Library/Logs/com.apple.WebDriver | tail -n 4")
print("DIAG end", flush=True)
sys.exit(status if status >= 0 else 128 - status)
