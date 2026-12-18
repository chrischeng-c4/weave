#!/usr/bin/env python3
"""Run every workspace suite that declares a Chromium test and verify each result."""
import json
import os
import re
import subprocess
from collections import Counter
from pathlib import Path

# The marker is the contract in AGENTS.md. A disabled test target must not
# silently turn a green job into a partial run.
MARKER = re.compile(r'^\s*#\[ignore\s*=\s*"needs Chromium"\]', re.M)
CASE = re.compile(r'^\s*(?:async\s+)?fn\s+(\w+)\s*\(', re.M)
PASS = re.compile(r'^test (?:\w+::)*(\w+)(?: - should panic)? \.\.\. ok$', re.M)


def inventory(package):
    root = Path(package["manifest_path"]).parent
    names = Counter()
    for folder in ("src", "tests"):
        for path in (root / folder).rglob("*.rs"):
            text = path.read_text(encoding="utf-8")
            for marker in MARKER.finditer(text):
                case = CASE.search(text, marker.end())
                if not case:
                    raise SystemExit(f"Missing test after Chromium marker in {path}")
                names[case[1]] += 1
    return names


def main():
    os.chdir(Path(__file__).resolve().parents[1])
    os.environ.pop("WEAVE_PKG_DIR", None)  # Test the current checkout's Wasm.
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"]
    )
    total = 0
    for package in json.loads(metadata)["packages"]:
        expected = inventory(package)
        if not expected:
            continue
        name = package["name"]
        result = subprocess.run(
            ["cargo", "test", "--locked", "-p", name, "--",
             "--include-ignored", "--test-threads=1", "--format=pretty"],
            stdout=subprocess.PIPE, text=True,
        )
        print(result.stdout, end="", flush=True)
        result.check_returncode()
        missing = expected - Counter(PASS.findall(result.stdout))
        if missing:
            raise SystemExit(f"{name} skipped Chromium tests: {sorted(missing.elements())}")
        total += sum(expected.values())
    if not total:
        raise SystemExit("No Chromium tests discovered")
    print(f"Verified {total} Chromium tests")


if __name__ == "__main__":
    main()
