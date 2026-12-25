#!/usr/bin/env python3
"""Run the tests that a browser can run, and verify the result of each one."""
import argparse
import json
import os
import re
import subprocess
from collections import Counter
from pathlib import Path

# The markers are the contract in AGENTS.md, with the browsers that run them.
# Safari comes later: "needs any browser" is for it too. A disabled test target
# must not silently turn a green job into a partial run.
MARKERS = {
    "needs Chromium": {"chromium"},
    "needs Chromium or Firefox": {"chromium", "firefox"},
    "needs any browser": {"chromium", "firefox"},
}
MARKER = re.compile(r'^\s*#\[ignore(?:\s*=\s*"([^"]*)")?\s*\]', re.M)
# Each attribute that can ignore a test, in any form. Lines that are only a
# comment do not count.
IGNORE = re.compile(r'#\s*\[[^\]]*\bignore\b[^\]]*\]')
COMMENT = re.compile(r'^\s*//.*$', re.M)
CASE = re.compile(r'^\s*(?:async\s+)?fn\s+(\w+)\s*\(', re.M)
LISTED = re.compile(r'^((?:\w+::)*(\w+)): test$', re.M)
PASS = re.compile(r'^test (?:\w+::)*(\w+)(?: - should panic)? \.\.\. ok$', re.M)


def packages():
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"]
    )
    return json.loads(metadata)["packages"]


def inventory(package, browser):
    """The names of the marked tests of the package that this browser runs."""
    root = Path(package["manifest_path"]).parent
    names = Counter()
    others = set()
    for folder in ("src", "tests"):
        for path in (root / folder).rglob("*.rs"):
            text = COMMENT.sub("", path.read_text(encoding="utf-8"))
            # A form that MARKER does not know would leave its test out.
            for other in IGNORE.finditer(MARKER.sub("", text)):
                raise SystemExit(f"Unknown marker in {path}: {other[0]}")
            for marker in MARKER.finditer(text):
                if marker[1] not in MARKERS:
                    raise SystemExit(f"Unknown marker in {path}: {marker[0].strip()}")
                case = CASE.search(text, marker.end())
                if not case:
                    raise SystemExit(f"Missing test after a browser marker in {path}")
                if browser in MARKERS[marker[1]]:
                    names[case[1]] += 1
                else:
                    others.add(case[1])
    # The tests are chosen by name, so a name must not mean both.
    both = sorted(others & set(names))
    if both:
        raise SystemExit(f"{package['name']}: {both} have two markers for one name")
    return names


def cargo_test(name, *arguments):
    return subprocess.run(
        # Each test program runs, also after one that failed.
        ["cargo", "test", "--locked", "--no-fail-fast", "-p", name, "--", *arguments],
        stdout=subprocess.PIPE, text=True,
    )


def run(name, expected, browser):
    chosen = ["--include-ignored"]
    if browser != "chromium":
        # Chromium runs the whole suite. Another browser runs only its tests.
        listed = cargo_test(name, "--list", "--ignored")
        listed.check_returncode()
        paths = sorted({path for path, case in LISTED.findall(listed.stdout) if case in expected})
        chosen = ["--ignored", "--exact", *paths]
    result = cargo_test(name, *chosen, "--test-threads=1", "--format=pretty")
    print(result.stdout, end="", flush=True)
    if result.returncode:
        return False
    missing = expected - Counter(PASS.findall(result.stdout))
    if missing:
        raise SystemExit(f"{name} skipped tests of {browser}: {sorted(missing.elements())}")
    return True


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--browser", choices=["chromium", "firefox"], default="chromium")
    browser = parser.parse_args(arguments).browser
    os.chdir(Path(__file__).resolve().parents[1])
    os.environ.pop("WEAVE_PKG_DIR", None)  # Test the current checkout's Wasm.
    os.environ["WEAVE_BROWSER"] = browser
    total = 0
    failed = []
    # First every package, so that a wrong marker fails before a long run.
    for package, expected in [(p, inventory(p, browser)) for p in packages()]:
        if expected:
            # A failure does not stop the run: the log names all of them.
            if not run(package["name"], expected, browser):
                failed.append(package["name"])
            total += sum(expected.values())
    if failed:
        raise SystemExit(f"Failed in {browser}: {', '.join(failed)}")
    if not total:
        raise SystemExit(f"No tests for {browser}")
    print(f"Verified {total} tests in {browser}")


if __name__ == "__main__":
    main()
