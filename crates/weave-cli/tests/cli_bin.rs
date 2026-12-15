//! End-to-end tests invoking the compiled `weave` CLI binary.

use std::process::Command;

#[test]
fn weave_cli_llm_and_error_paths() {
    let bin = env!("CARGO_BIN_EXE_weave");

    let out = Command::new(bin)
        .args(["llm", "--topic", "outline", "--format", "md"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out);
    assert!(!out.stdout.is_empty());

    let out = Command::new(bin)
        .args(["llm", "--topic", "outline", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = Command::new(bin)
        .args(["llm", "--topic", "no-such-topic"])
        .output()
        .unwrap();
    assert!(!out.status.success());

    let out = Command::new(bin)
        .args(["build", "--manifest-path", "/no/such/weave/Cargo.toml"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("weave:"), "{stderr}");
}
