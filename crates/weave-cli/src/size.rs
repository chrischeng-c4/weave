//! The Brotli files and the size line of `weave build --release` (ADR 0039).
//! Level 11 and window 22 are used once at build time; the server serves the
//! verified `.br` bytes instead of compressing.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};

use crate::package;

/// The Brotli level of `weave build --release` (ADR 0039).
const BROTLI_LEVEL: i32 = 11;
/// The default Brotli window, matching the server and `tower-http`.
const BROTLI_WINDOW: i32 = 22;

/// A browser file over this many bytes with Brotli is over the limit (ADR 0035).
const WARN_ABOVE: u64 = 300_000;

/// The guide about a small browser file, on GitHub.
const GUIDE: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/main/docs/operations/small-browser-file.md"
);

/// The size of a browser file: its bytes, and the bytes with Brotli.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) raw: u64,
    pub(crate) brotli: u64,
}

/// Compresses `bytes` with Brotli level 11 and window 22.
fn compress(bytes: &[u8]) -> Result<Vec<u8>> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: BROTLI_LEVEL,
        lgwin: BROTLI_WINDOW,
        ..Default::default()
    };
    let mut compressed = Vec::new();
    brotli::enc::BrotliCompress(&mut &bytes[..], &mut compressed, &params)
        .context("cannot compress the browser file with Brotli")?;
    Ok(compressed)
}

fn brotli_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".br");
    PathBuf::from(name)
}

/// Writes `<file>.br` beside each file below `dir` that becomes smaller with
/// Brotli level 11 (ADR 0039). Returns the size of `wasm` from that same
/// compression, with no second compression.
pub(crate) fn compress_package(dir: &Path, wasm: &Path) -> Result<Size> {
    let mut found = Vec::new();
    package::files(dir, dir, &mut found)?;
    found.sort();
    let mut wasm_size = None;
    for (_, path) in found {
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let compressed = compress(&bytes)?;
        if compressed.len() < bytes.len() {
            let out = brotli_path(&path);
            fs::write(&out, &compressed)
                .with_context(|| format!("cannot write {}", out.display()))?;
        }
        if path == wasm {
            wasm_size = Some(Size {
                raw: bytes.len() as u64,
                brotli: compressed.len() as u64,
            });
        }
    }
    wasm_size.ok_or_else(|| anyhow!("cannot find {}", wasm.display()))
}

/// The size of the file at `path`. The file is read and compressed in memory.
#[cfg(test)]
pub(crate) fn measure(path: &Path) -> Result<Size> {
    let bytes = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let compressed = compress(&bytes)?;
    Ok(Size {
        raw: bytes.len() as u64,
        brotli: compressed.len() as u64,
    })
}

/// The line that `weave build --release` prints. A script can read the numbers.
pub(crate) fn line(size: &Size) -> String {
    format!(
        "browser file: raw {} bytes, brotli level {BROTLI_LEVEL} {} bytes",
        size.raw, size.brotli
    )
}

/// The warning for a file over the limit, or `None`.
pub(crate) fn warning(size: &Size) -> Option<String> {
    (size.brotli > WARN_ABOVE).then(|| {
        format!(
            "the browser file is {} bytes with brotli level {BROTLI_LEVEL}, over the limit of {WARN_ABOVE} bytes: see {GUIDE}",
            size.brotli
        )
    })
}

/// Prints the size of the browser file and its warning.
pub(crate) fn report(size: &Size) {
    println!("{}", line(size));
    if let Some(text) = warning(size) {
        eprintln!("weave: {text}");
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Size, compress_package, line, warning};

    const DOCS: &str =
        "https://github.com/chrischeng-c4/weave/blob/main/docs/operations/small-browser-file.md";

    /// The Brotli size with level 11 and window 22.
    fn reference(bytes: &[u8]) -> u64 {
        let params = brotli::enc::BrotliEncoderParams {
            quality: 11,
            lgwin: 22,
            ..Default::default()
        };
        let mut out = Vec::new();
        brotli::enc::BrotliCompress(&mut &bytes[..], &mut out, &params).unwrap();
        out.len() as u64
    }

    #[test]
    fn the_line_has_the_raw_and_the_brotli_size_in_bytes() {
        let size = Size {
            raw: 370_314,
            brotli: 115_477,
        };
        assert_eq!(
            line(&size),
            "browser file: raw 370314 bytes, brotli level 11 115477 bytes"
        );
    }

    #[test]
    fn a_file_of_exactly_300000_bytes_with_brotli_is_not_over_the_limit() {
        assert!(
            warning(&Size {
                raw: 900_000,
                brotli: 300_000,
            })
            .is_none()
        );
    }

    #[test]
    fn a_file_of_300001_bytes_with_brotli_is_over_the_limit_and_names_the_guide() {
        let text = warning(&Size {
            raw: 900_000,
            brotli: 300_001,
        })
        .expect("a warning above 300,000 bytes with Brotli");
        assert!(text.contains("300001"), "{text}");
        assert!(text.contains(DOCS), "{text}");
    }

    #[test]
    fn the_limit_counts_brotli_and_not_the_raw_size() {
        assert!(
            warning(&Size {
                raw: 900_000,
                brotli: 200_000,
            })
            .is_none()
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error_and_not_a_panic() {
        let missing = std::env::temp_dir().join("weave-size-no-such-file-for-the-test");
        assert!(compress_package(&missing, &missing.join("app_bg.wasm")).is_err());
    }

    #[test]
    fn compress_package_returns_the_raw_and_brotli_length_of_the_wasm_file() {
        let dir = std::env::temp_dir().join(format!("weave-size-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app_bg.wasm");
        let bytes: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(&path, &bytes).unwrap();
        let size = compress_package(&dir, &path).unwrap();
        assert_eq!(size.raw, bytes.len() as u64);
        assert_eq!(size.brotli, reference(&bytes));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn compress_package_writes_brotli_for_smaller_files_and_snippets() {
        let dir = std::env::temp_dir().join(format!("weave-size-pkg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("snippets/x")).unwrap();
        let text: Vec<u8> = (0..5_000u32).map(|i| (i % 64) as u8 + b'a').collect();
        let mut state = 0x2545_f491_u32;
        let noise: Vec<u8> = (0..2_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let wasm = dir.join("app_bg.wasm");
        fs::write(&wasm, &text).unwrap();
        fs::write(dir.join("app.js"), &text).unwrap();
        fs::write(dir.join("snippets/x/inline.js"), &text).unwrap();
        fs::write(dir.join("noise.bin"), &noise).unwrap();

        let size = super::compress_package(&dir, &wasm).unwrap();
        assert_eq!(size.raw, text.len() as u64);
        assert_eq!(size.brotli, reference(&text));
        for rel in ["app_bg.wasm.br", "app.js.br", "snippets/x/inline.js.br"] {
            let br = fs::read(dir.join(rel)).unwrap();
            assert_eq!(br.len() as u64, reference(&text), "{rel}");
        }
        assert!(!dir.join("noise.bin.br").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
