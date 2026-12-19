//! `wasm-opt` of binaryen for a release build.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow};
use clap::ValueEnum;

/// The features that Rust 1.99.1 turns on for `wasm32-unknown-unknown`, named
/// one by one so the result needs no newer browser than the input (ADR 0017).
const FLAGS: &[&str] = &[
    "-Oz",
    "--mvp-features",
    "--enable-bulk-memory",
    "--enable-multivalue",
    "--enable-mutable-globals",
    "--enable-nontrapping-float-to-int",
    "--enable-reference-types",
    "--enable-sign-ext",
];

/// What a release build does with `wasm-opt`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum WasmOpt {
    /// Use it when it is there and succeeds.
    #[default]
    Auto,
    /// Do not use it.
    Off,
    /// Fail when it is not there or fails.
    Require,
}

/// Replaces `wasm` with the output of `wasm-opt`.
pub(crate) fn optimize(wasm: &Path, mode: WasmOpt) -> Result<()> {
    if mode == WasmOpt::Off {
        return Ok(());
    }
    let output = wasm.with_extension("opt");
    let result = run(wasm, &output).and_then(|()| {
        fs::rename(&output, wasm).with_context(|| format!("cannot write {}", wasm.display()))
    });
    let _ = fs::remove_file(&output);
    match result {
        Err(error) if mode == WasmOpt::Auto => {
            eprintln!("weave: {error:#}; the WebAssembly file is not optimized");
            Ok(())
        }
        result => result,
    }
}

fn run(input: &Path, output: &Path) -> Result<()> {
    let status = Command::new("wasm-opt")
        .args(FLAGS)
        .arg(input)
        .arg("-o")
        .arg(output)
        .status()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => anyhow!("wasm-opt is not in PATH (it is part of binaryen)"),
            _ => anyhow!("cannot run wasm-opt: {error}"),
        })?;
    if !status.success() {
        return Err(anyhow!("wasm-opt failed with {status}"));
    }
    if !fs::read(output).is_ok_and(|bytes| bytes.starts_with(b"\0asm")) {
        return Err(anyhow!("wasm-opt wrote no WebAssembly file"));
    }
    Ok(())
}
