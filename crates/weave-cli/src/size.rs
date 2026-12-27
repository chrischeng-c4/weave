//! The size of the browser file that `weave build --release` prints (issue 225).
//! The Brotli level is the one of the server (ADR 0036), so the number is the
//! number of bytes that a browser gets.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

/// The Brotli level of the server: `LEVEL` in `crates/weave/src/compressed.rs`.
const BROTLI_LEVEL: i32 = 6;
/// The window of the server: tower-http sets only the level, so this is the default of Brotli.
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

/// The size of the file at `path`. The file is read and compressed in memory.
pub(crate) fn measure(path: &Path) -> Result<Size> {
    let bytes = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let params = brotli::enc::BrotliEncoderParams {
        quality: BROTLI_LEVEL,
        lgwin: BROTLI_WINDOW,
        ..Default::default()
    };
    let mut compressed = Vec::new();
    brotli::enc::BrotliCompress(&mut &bytes[..], &mut compressed, &params)
        .context("cannot compress the browser file with Brotli")?;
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

/// Prints the size of the file at `wasm` and its warning. A file that cannot
/// be measured gives a warning only: the build has succeeded.
pub(crate) fn report(wasm: &Path) {
    match measure(wasm) {
        Ok(size) => {
            println!("{}", line(&size));
            if let Some(text) = warning(&size) {
                eprintln!("weave: {text}");
            }
        }
        Err(error) => eprintln!("weave: cannot measure the browser file: {error:#}"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Size, line, measure, warning};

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
        assert!(measure(&missing).is_err());
    }

    #[test]
    fn measure_gives_the_raw_length_and_the_brotli_length_of_the_file() {
        let dir = std::env::temp_dir().join(format!("weave-size-unit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app_bg.wasm");
        let bytes: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(&path, &bytes).unwrap();
        let size = measure(&path).unwrap();
        assert_eq!(size.raw, bytes.len() as u64);
        assert_eq!(size.brotli, reference(&bytes));
        fs::remove_dir_all(&dir).unwrap();
    }
}
