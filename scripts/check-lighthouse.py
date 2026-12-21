#!/usr/bin/env python3
"""Run Lighthouse on the example pages and compare the results with their limits.

See docs/adr/0027-lighthouse-check.md and docs/operations/lighthouse.md.
"""
import argparse
import contextlib
import functools
import http.server
import json
import math
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LIGHTHOUSE = ROOT / "scripts" / "lighthouse"
LIMITS = LIGHTHOUSE / "limits.json"
# Seconds for one Lighthouse run, and for a server to stop.
TIMEOUT = 180
STOP_TIMEOUT = 10

# ---- The interface to Lighthouse -------------------------------------------
# Everything that depends on this implementation of Lighthouse is here: how to
# install it, the command, the flags and the JSON fields that are read. A
# Lighthouse in another language replaces this block.

INSTALL = ["npm", "ci", "--no-audit", "--no-fund", "--ignore-scripts"]
BINARY = Path("node_modules", ".bin", "lighthouse")
# The variable that names the browser.
BROWSER_VARIABLE = "CHROME_PATH"
SCORED = ("accessibility", "best-practices", "seo")
CATEGORIES = ("performance", *SCORED)
SIZES = ("js", "wasm", "css")


class CheckError(Exception):
    """A page could not be measured."""


def command(binary, url, output):
    # Lighthouse makes a temporary browser profile for each run.
    return [
        str(binary),
        url,
        "--output=json",
        f"--output-path={output}",
        "--only-categories=" + ",".join(CATEGORIES),
        "--chrome-flags=--headless=new",
        # Without it, the first run asks a question and waits.
        "--no-enable-error-reporting",
        "--quiet",
    ]


def size_kind(mime, resource_type):
    if mime == "application/wasm":
        return "wasm"
    if resource_type == "Script" or mime.endswith("javascript"):
        return "js"
    if resource_type == "Stylesheet" or mime == "text/css":
        return "css"
    return None


def read_report(report):
    """The scores, the sizes and the failed audits of one JSON report.

    Fields: `runtimeError.code`, `requestedUrl`, `finalDisplayedUrl`,
    `categories.<id>.score` (0 to 1),
    `categories.<id>.auditRefs[].{id,weight}`, `audits.<id>.score`, and
    `audits.network-requests.details.items[].{url,mimeType,resourceType,
    resourceSize,statusCode}`.
    """
    error = report.get("runtimeError")
    if error and error.get("code") not in (None, "NO_ERROR"):
        raise CheckError(f"{error['code']}: {error.get('message', '')}")
    # The other page could meet the limits of this one.
    asked, shown = report.get("requestedUrl"), report.get("finalDisplayedUrl")
    if asked != shown:
        raise CheckError(f"{asked} was redirected to {shown}")

    scores, failed = {}, {}
    for name in CATEGORIES:
        category = report.get("categories", {}).get(name, {})
        score = category.get("score")
        # Performance has no limit, so a run without its score still counts.
        if score is None and name in SCORED:
            raise CheckError(f"no score for {name}")
        scores[name] = None if score is None else math.floor(score * 100 + 0.5)
        failed[name] = [
            ref["id"]
            for ref in category.get("auditRefs", [])
            if ref.get("weight")
            and (score := report["audits"].get(ref["id"], {}).get("score")) is not None
            and score < 1
        ]

    requests = (
        report.get("audits", {}).get("network-requests", {}).get("details", {}).get("items")
    )
    if not requests:
        raise CheckError("the report has no request")
    sizes = dict.fromkeys(SIZES, 0)
    for item in requests:
        url = item["url"]
        if url.startswith("data:"):
            continue
        # A file that is missing would make the page smaller and pass. The
        # answer is often an HTML page, so every type counts. A request that
        # the network lost has the status -1. The browser asks
        # for `/favicon.ico` by itself; best practices counts that one.
        status = item.get("statusCode", -1)
        if not 200 <= status < 400 and not url.endswith("/favicon.ico"):
            raise CheckError(f"status {status} for {url}")
        kind = size_kind(item.get("mimeType", ""), item.get("resourceType", ""))
        if kind:
            sizes[kind] += item["resourceSize"]
    return {"scores": scores, "sizes": sizes, "failed": failed}


# ---- The limits ------------------------------------------------------------


def evaluate(results, limits):
    """The limits that the runs of one page break. The worst run counts."""
    problems = []
    for name in SCORED:
        worst = min(results, key=lambda result: result["scores"][name])
        score = worst["scores"][name]
        if name not in limits:
            problems.append(f"no limit for {name}")
        elif score < limits[name]:
            audits = ", ".join(worst["failed"][name])
            problems.append(f"{name} {score} < {limits[name]} ({audits})")
    for name in SIZES:
        size = max(result["sizes"][name] for result in results)
        if name not in limits:
            problems.append(f"no limit for {name}")
        elif size > limits[name]:
            problems.append(f"{name} {size} bytes > {limits[name]}")
    return problems


def limits_from(results):
    """The limits of one page, from a measurement (ADR 0027)."""
    limits = {name: min(result["scores"][name] for result in results) for name in SCORED}
    for name in SIZES:
        size = max(result["sizes"][name] for result in results)
        # 10 % more, rounded up to a whole KiB. Integers: no rounding error.
        limits[name] = -(-size * 11 // (10 * 1024)) * 1024
    return limits


# ---- Build and serve -------------------------------------------------------


def run(args, **kwargs):
    print("+ " + " ".join(map(str, args)), flush=True)
    return subprocess.run(list(map(str, args)), check=True, cwd=ROOT, **kwargs)


def target_dir():
    metadata = run(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        stdout=subprocess.PIPE,
    )
    return Path(json.loads(metadata.stdout)["target_directory"])


def build(app, extra=()):
    run([
        "cargo", "run", "--locked", "-p", "weave-cli", "--", "build", "--release",
        "--locked", "--wasm-opt", "require",
        "--manifest-path", Path("examples", app, "Cargo.toml"), *extra,
    ])


@contextlib.contextmanager
def app_server(app, target, work):
    """The release server of an example, on a free port."""
    environment = dict(os.environ)
    environment.pop("WEAVE_DEV_BUILD", None)
    environment.pop("WEAVE_STATIC_DIR", None)
    environment.update(
        WEAVE_ADDR="127.0.0.1:0",
        WEAVE_PKG_DIR=str(target / "weave" / app / "pkg"),
        WEAVE_PUBLIC_DIR=str(ROOT / "examples" / app / "public"),
    )
    log = work / f"{app}-server.log"
    with log.open("w") as stream:
        process = subprocess.Popen(
            [target / "release" / app], env=environment, stderr=stream, cwd=ROOT
        )
    try:
        deadline = time.monotonic() + 30
        while True:
            found = re.search(r"listening on (http://\S+)\n", log.read_text())
            if found:
                break
            if process.poll() is not None or time.monotonic() > deadline:
                raise CheckError(f"the server of {app} did not start:\n{log.read_text()}")
            time.sleep(0.05)
        yield found[1]
    finally:
        process.terminate()
        try:
            process.wait(timeout=STOP_TIMEOUT)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".wasm": "application/wasm",
        ".webmanifest": "application/manifest+json",
    }

    def log_message(self, *_):
        pass


@contextlib.contextmanager
def file_server(folder):
    """A plain static file server, as a static host is."""
    handler = functools.partial(QuietHandler, directory=str(folder))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_address[1]}"
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def install(work):
    """Lighthouse of the lock file, outside of the repository."""
    folder = work / "npm"
    folder.mkdir(parents=True, exist_ok=True)
    changed = False
    for name in ("package.json", "package-lock.json"):
        wanted = (LIGHTHOUSE / name).read_bytes()
        if not (folder / name).is_file() or (folder / name).read_bytes() != wanted:
            (folder / name).write_bytes(wanted)
            changed = True
    if changed or not (folder / BINARY).is_file():
        print("+ " + " ".join(INSTALL), flush=True)
        subprocess.run(INSTALL, check=True, cwd=folder)
    return folder / BINARY


def stop_tree(process):
    """Kill a Lighthouse run with its browser, and remove the browser profile.

    chrome-launcher starts Chrome in a process group of its own, so the group
    of Lighthouse does not hold it. The processes are found by their parents.
    """
    listed = subprocess.run(
        ["ps", "-A", "-ww", "-o", "pid=,ppid=,args="],
        stdout=subprocess.PIPE, text=True, errors="replace", check=True,
    ).stdout
    rows = [line.split(None, 2) for line in listed.splitlines()]
    tree, found = [process.pid], {}
    for parent in tree:
        for fields in rows:
            if int(fields[1]) == parent:
                tree.append(int(fields[0]))
                found[int(fields[0])] = fields[2] if len(fields) > 2 else ""
    for pid in tree:
        with contextlib.suppress(ProcessLookupError):
            os.kill(pid, signal.SIGKILL)
    process.communicate()
    for args in found.values():
        profile = re.search(r"--user-data-dir=(\S+)", args)
        # Only a profile that chrome-launcher made.
        if profile and Path(profile[1]).name.startswith("lighthouse."):
            shutil.rmtree(profile[1], ignore_errors=True)


def measure(binary, url, output):
    environment = dict(os.environ)
    if browser := os.environ.get("WEAVE_CHROMIUM"):
        environment[BROWSER_VARIABLE] = browser
    # A report of an earlier run must not be read as this one.
    output.write_text("")
    process = subprocess.Popen(
        command(binary, url, output),
        env=environment, stderr=subprocess.PIPE, text=True, start_new_session=True,
    )
    try:
        _, stderr = process.communicate(timeout=TIMEOUT)
    except subprocess.TimeoutExpired:
        stop_tree(process)
        raise CheckError(f"Lighthouse did not end in {TIMEOUT} seconds") from None
    except BaseException:
        # Its own session does not get the Ctrl-C of the terminal.
        stop_tree(process)
        raise
    text = output.read_text()
    if not text:
        raise CheckError(f"Lighthouse stopped with {process.returncode}: {stderr[-2000:]}")
    try:
        return read_report(json.loads(text))
    except (json.JSONDecodeError, KeyError, TypeError, AttributeError) as error:
        raise CheckError(f"the report cannot be read: {error!r}") from error


# ---- The check -------------------------------------------------------------


def row(target, path, results, problems):
    def span(values):
        values = [value for value in values if value is not None]
        if not values:
            return "n/a"
        low, high = min(values), max(values)
        return str(low) if low == high else f"{low}–{high}"

    scores = [span([r["scores"][name] for r in results]) for name in CATEGORIES]
    sizes = [span([r["sizes"][name] for r in results]) for name in SIZES]
    cells = [target, f"`{path}`", *scores, *sizes, "; ".join(problems) or "ok"]
    return "| " + " | ".join(cells) + " |"


HEADER = (
    "| Target | Page | Performance | Accessibility | Best practices | SEO "
    "| JS bytes | Wasm bytes | CSS bytes | Result |\n" + "|---" * 10 + "|"
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=1, help="measure each page N times")
    parser.add_argument("--update-limits", action="store_true", help="write new limits")
    parser.add_argument("--skip-build", action="store_true", help="use the last build")
    parser.add_argument(
        "--work-dir", type=Path,
        help="for Lighthouse, the static site and the reports (default: a new one)",
    )
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs is at least 1")
    if args.skip_build and not args.work_dir:
        parser.error("--skip-build needs the --work-dir of the last build")

    # A fixed folder in /tmp could belong to another user of the machine.
    work = (args.work_dir or Path(tempfile.mkdtemp(prefix="weave-lighthouse-"))).resolve()
    print(f"work folder: {work}", flush=True)
    reports = work / "reports"
    reports.mkdir(parents=True, exist_ok=True)
    limits = json.loads(LIMITS.read_text())
    binary = install(work)
    target = target_dir()
    site = work / "guide-site"
    if not args.skip_build:
        os.environ.pop("WEAVE_PKG_DIR", None)
        os.environ.pop("WEAVE_PUBLIC_DIR", None)
        # The export also builds the server and the browser package of `guide`.
        build("guide", ["--static", "--out", site])
        build("surface-showcase")

    servers = {
        "guide": lambda: app_server("guide", target, work),
        "guide-static": lambda: file_server(site),
        "surface-showcase": lambda: app_server("surface-showcase", target, work),
    }
    rows, failures, measured = [], [], []

    def unmeasured(name, path, problem):
        rows.append(f"| {name} | `{path}` |" + " |" * 7 + f" {problem} |")
        failures.append(f"{name} {path}: {problem}")

    for name, pages in limits.items():
        waiting = list(pages)
        try:
            with servers[name]() as origin:
                while waiting:
                    path = waiting[0]
                    slug = re.sub(r"[^a-z0-9]+", "-", path.lower()).strip("-") or "root"
                    results, problems = [], []
                    for number in range(1, args.runs + 1):
                        print(f"{name} {path} (run {number})", flush=True)
                        try:
                            # Two paths can have one slug, so the position is in the name.
                            position = list(pages).index(path)
                            output = reports / f"{name}-{position}-{slug}-{number}.json"
                            results.append(measure(binary, origin + path, output))
                        except CheckError as error:
                            problems.append(str(error).replace("\n", " "))
                            break
                    if results and not problems:
                        if args.update_limits:
                            pages[path] = limits_from(results)
                        else:
                            problems = evaluate(results, pages[path])
                    if results:
                        rows.append(row(name, path, results, problems))
                        measured.append({"target": name, "page": path, "runs": results})
                        failures += [f"{name} {path}: {problem}" for problem in problems]
                    else:
                        unmeasured(name, path, problems[0])
                    waiting.pop(0)
        except (CheckError, OSError) as error:
            # The other targets are still measured.
            for path in waiting:
                unmeasured(name, path, str(error).replace("\n", " "))

    table = "\n".join([HEADER, *rows])
    print("\n" + table)
    (reports / "results.json").write_text(json.dumps(measured, indent=2) + "\n")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as stream:
            stream.write(f"## Lighthouse\n\n{table}\n")
    if failures:
        print("\nFailed:\n" + "\n".join(f"- {failure}" for failure in failures))
        return 1
    if args.update_limits:
        LIMITS.write_text(json.dumps(limits, indent=2) + "\n")
        print(f"\nWrote {LIMITS.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
