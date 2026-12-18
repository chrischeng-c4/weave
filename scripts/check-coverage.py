#!/usr/bin/env python3
"""Measure native coverage and require all four aggregate thresholds."""
import json
import os
import re
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

from coverage_gate import enforce, evaluate

NIGHTLY = "nightly-2026-11-15"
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


def inventory(raw, args, details):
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
                         lines=lines, unmeasured_reason=reason, **details.get(path, {})))
    return rows


def compiler(env):
    output = subprocess.check_output(["rustc", "-vV"], text=True, env=env)
    return output.splitlines()[0], output.split("host: ")[1].splitlines()[0]


def package_lines(rows, total):
    counts = defaultdict(lambda: [0, 0])
    for row in rows:
        count = counts[row["package"] or "other"]
        if row["lines"] is not None:
            count[0] += row["lines"]["covered"]
            count[1] += row["lines"]["count"]
    for i, key in enumerate(("covered", "count")):
        if sum(pair[i] for pair in counts.values()) != total[key]:
            raise SystemExit("Package counts disagree with the raw LLVM total")
    for name, (covered, count) in sorted(counts.items()):
        value = f"{covered}/{count} ({covered/count:.2%})" if count else "unmeasured"
        print(f"{name} lines: {value}")


def collect(path, args, env, options):
    # Keep profiles from different compilers separate. Release the build
    # directory before the next pass to bound disk use on hosted runners.
    with tempfile.TemporaryDirectory(dir=path.parent.parent, prefix="coverage-build-") as build:
        # This directory is new. Cargo cannot clean it before creating CACHEDIR.TAG.
        subprocess.run(
            ["cargo", "llvm-cov", *args, *options, "--no-clean", "--json", "--output-path", str(path)],
            env=dict(env, CARGO_LLVM_COV_TARGET_DIR=build, CARGO_BUILD_BUILD_DIR=build),
            check=True,
        )
    (data,) = json.loads(path.read_text())["data"]
    return data


def main():
    os.chdir(ROOT)
    folder = Path(os.environ.get("RUNNER_TEMP", os.environ.get("CARGO_TARGET_DIR", "target")))
    directory = folder.resolve() / "coverage"
    directory.mkdir(parents=True, exist_ok=True)
    for name in ("scope.json", "llvm.json", "llvm-branches.json"):
        (directory / name).unlink(missing_ok=True)
    args = sys.argv[1:]
    stable, target = compiler(os.environ)
    branch_env = dict(os.environ, RUSTUP_TOOLCHAIN=NIGHTLY)
    nightly, branch_target = compiler(branch_env)
    if target != branch_target:
        raise SystemExit("Coverage toolchains must target the same host")
    # Run trybuild with the same compiler that produced the diagnostic snapshots.
    branch_env["WEAVE_TEST_SYSROOT"] = subprocess.check_output(
        ["rustc", "--print", "sysroot"], text=True
    ).strip()
    runner = "CARGO_TARGET_" + target.upper().replace("-", "_") + "_RUNNER"
    branch_env[runner] = f"{sys.executable} {ROOT / 'scripts/coverage_runner.py'}"

    native = collect(directory / "llvm.json", args, os.environ, ["--summary-only"])
    instrumented = collect(directory / "llvm-branches.json", args, branch_env,
                           ["--branch", "--skip-functions"])
    metrics, details = evaluate(native, instrumented)
    rows = inventory(native, args, details)
    package_lines(rows, native["totals"]["lines"])
    commit = os.environ.get("GITHUB_SHA") or subprocess.check_output(
        ["git", "rev-parse", "HEAD"], text=True
    ).strip()
    scope = dict(commit=commit, target=target, rustc=stable, cargo_llvm_cov_args=args,
                 branch_rustc=nightly, branch_toolchain=NIGHTLY, gate=metrics,
                 totals=native["totals"], files=rows)
    (directory / "scope.json").write_text(json.dumps(scope, indent=2) + "\n")
    enforce(metrics, os.environ.get("GITHUB_STEP_SUMMARY"))


if __name__ == "__main__":
    main()
