#!/usr/bin/env python3
"""Keep the LLVM gate intact and annotate its raw, per-file denominators."""
import json
import os
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TEST_MARKER = re.compile(r"(?m)^\s*#\[(?:cfg\(test\)|(?:tokio::)?test)\]")


def purpose(path):
    # These labels never filter the LLVM input. Files with inline tests keep
    # their entire measured denominator, since line totals cannot split them.
    if "tests" in path.parts or path.stem.endswith(("_tests", "-tests")):
        return "test"
    if path.parts[:2] == ("crates", "weave-browser-test") or path.name == "testing.rs":
        return "test support"
    if "benches" in path.parts:
        return "benchmark"
    if "examples" in path.parts:
        return "example"
    if TEST_MARKER.search(path.read_text(encoding="utf-8")):
        return "source with test markers"
    return "source"


def inventory(raw, args):
    packages = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"]
    ))["packages"]
    roots = {Path(p["manifest_path"]).parent.resolve(): p["name"] for p in packages}
    selected = {args[i + 1] for i, arg in enumerate(args) if arg in ("-p", "--package")}
    if "--workspace" in args:
        selected = set(roots.values())
    measured = {Path(f["filename"]).resolve(): f["summary"]["lines"] for f in raw["files"]}
    paths = set(measured)
    for root in roots:
        for folder in ("src", "tests", "examples", "benches"):
            paths.update((root / folder).rglob("*.rs"))
        if (root / "build.rs").is_file():
            paths.add(root / "build.rs")

    rows = []
    for path in sorted(paths):
        package = next((roots[base] for base in path.parents if base in roots), None)
        rel = path.relative_to(ROOT) if path.is_relative_to(ROOT) else None
        kind = purpose(rel) if rel else "outside workspace"
        lines = measured.get(path)
        reason = None
        if lines is None:
            if package not in selected:
                reason = "outside selected packages"
            elif kind == "test":
                reason = "test file outside LLVM report"
            elif str(rel) == "crates/weave-view/src/dom.rs" or "dom" in rel.parts:
                reason = "wasm32 browser module"
            else:
                reason = "no mapped lines in this target, feature set or report"
        rows.append(dict(package=package, path=str(rel or path.name), purpose=kind,
                         lines=lines, unmeasured_reason=reason))
    return rows


def report(directory, args):
    (data,) = json.loads((directory / "llvm.json").read_text())["data"]
    rows = inventory(data, args)
    counts = defaultdict(lambda: [0, 0])
    for row in rows:
        count = counts[row["package"] or "other"]
        if row["lines"] is not None:
            count[0] += row["lines"]["covered"]
            count[1] += row["lines"]["count"]
    totals = data["totals"]
    for i, key in enumerate(("covered", "count")):
        if sum(pair[i] for pair in counts.values()) != totals["lines"][key]:
            raise SystemExit("File counts disagree with the raw LLVM total")
    host = subprocess.check_output(["rustc", "-vV"], text=True)
    commit = os.environ.get("GITHUB_SHA") or subprocess.check_output(
        ["git", "rev-parse", "HEAD"], text=True
    ).strip()
    scope = dict(commit=commit, target=host.split("host: ")[1].splitlines()[0],
                 rustc=host.splitlines()[0], cargo_llvm_cov_args=args, totals=totals, files=rows)
    (directory / "scope.json").write_text(json.dumps(scope, indent=2) + "\n")
    for name, (covered, total) in sorted(counts.items()):
        value = f"{covered}/{total} ({covered/total:.2%})" if total else "unmeasured"
        print(f"{name}: {value}")
    print("TOTAL", *(f"{key} {totals[key]['percent']:.2f}%" for key in
                     ("regions", "functions", "lines")))
    if not totals["lines"]["count"]:
        raise SystemExit("Empty coverage report")


def main():
    os.chdir(ROOT)
    folder = Path(os.environ.get("RUNNER_TEMP", os.environ.get("CARGO_TARGET_DIR", "target")))
    directory = folder / "coverage"
    directory.mkdir(parents=True, exist_ok=True)
    args = sys.argv[1:]
    raw = directory / "llvm.json"
    (directory / "scope.json").unlink(missing_ok=True)
    raw.unlink(missing_ok=True)
    result = subprocess.run(["cargo", "llvm-cov", *args, "--json", "--summary-only",
                             "--output-path", str(raw)])
    if raw.exists():
        report(directory, args)
    result.check_returncode()
    if not raw.exists():
        raise SystemExit("Missing LLVM output")


if __name__ == "__main__":
    main()
