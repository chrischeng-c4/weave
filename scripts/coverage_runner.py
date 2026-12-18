"""Run instrumented tests with the project's compiler for nested Cargo commands."""
import os
from pathlib import Path
import sys

# trybuild matches spans from the pinned stable compiler. The test executable
# itself is already instrumented by nightly. Keep its LLVM profile and loader
# environment, but never forward nightly flags to the fixture compiler.
stable = Path(os.environ.pop("WEAVE_TEST_SYSROOT")) / "bin"
for key in ("CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER"):
    os.environ.pop(key, None)
os.environ["CARGO"] = str(stable / "cargo")
os.environ["RUSTC"] = str(stable / "rustc")
os.environ.pop("RUSTUP_TOOLCHAIN", None)
os.execv(sys.argv[1], sys.argv[1:])
