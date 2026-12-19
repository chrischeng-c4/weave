#!/usr/bin/env python3
"""Test the checkout as a dependency of a new Cargo workspace."""
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
WEB = {"surface-material-html", "surface-material-tokens"}
NATIVE = {"surface", "surface-app", "surface-material", "surface-platform",
          "surface-wgpu", "weave-desktop", "taffy", "wgpu", "winit"}


def metadata(directory, *flags):
    return json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", *flags], cwd=directory
    ))["packages"]


def expected_source():
    packages = metadata(ROOT, "--locked", "--no-deps")
    sources = {d["source"] for p in packages for d in p["dependencies"]
               if d["name"] == "surface" or d["name"].startswith("surface-")}
    if len(sources) != 1:
        raise SystemExit(f"Expected one Surface source, found {sources}")
    source = sources.pop() or ""
    match = re.fullmatch(r"git\+https://github\.com/chrischeng-c4/surface\?rev=([0-9a-f]{40})", source)
    if not match:
        raise SystemExit(f"Expected a pinned Surface Git dependency, found {source}")
    return source + "#" + match[1]


def check(app, command, *flags):
    tree = subprocess.check_output(
        ["cargo", "tree", "--locked", "--edges", "normal", "--prefix", "none", *flags],
        cwd=app, text=True,
    )
    names = {line.split()[0] for line in tree.splitlines() if line.strip()}
    if not WEB <= names or NATIVE & names:
        raise SystemExit(f"Unexpected web graph: missing {WEB - names}, native {NATIVE & names}")
    subprocess.run(["cargo", command, "--locked", "--lib", *flags], cwd=app, check=True)


def main():
    source = expected_source()
    with TemporaryDirectory(prefix="weave-downstream-") as tmp:
        app = Path(tmp)
        # Only Weave comes from this checkout. Resolve Surface without overrides.
        manifest = f"""
[workspace]
resolver = "2"

[package]
name = "weave-consumer"
version = "0.0.0"
edition = "2024"
publish = false

[lib]
path = {json.dumps(str(ROOT / 'crates/weave-surface/tests/it/consumer.rs'))}

[features]
html = ["weave-surface/html"]
ssr = ["weave-surface/ssr", "weave/ssr", "dep:axum", "dep:tokio", "dep:tower"]

[dependencies]
weave = {{ path = {json.dumps(str(ROOT / 'crates/weave'))}, default-features = false }}
weave-surface = {{ path = {json.dumps(str(ROOT / 'crates/weave-surface'))}, default-features = false }}
axum = {{ version = "0.8", default-features = false, optional = true }}
tokio = {{ version = "1", features = ["macros", "rt"], optional = true }}
tower = {{ version = "0.5", features = ["util"], optional = true }}
"""
        (app / "Cargo.toml").write_text(manifest, encoding="utf-8")
        packages = metadata(app, "--features", "ssr")
        for name in sorted(WEB):
            resolved = [p for p in packages if p["name"] == name]
            if len(resolved) != 1 or resolved[0]["source"] != source:
                raise SystemExit(f"Expected exactly one {name} from {source}")
            print(name, resolved[0]["version"], source, flush=True)

        check(app, "test", "--features", "ssr")
        check(app, "check", "--target", "wasm32-unknown-unknown", "--features", "html")


if __name__ == "__main__":
    main()
