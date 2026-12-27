//! The size of the browser file that `weave build --release` prints (issue 225).
//! The Brotli level is the one of the server (ADR 0036), so the number is the
//! number of bytes that a browser gets.

// Stubs until the code commit uses them.
#![allow(dead_code)]

use std::path::Path;

use anyhow::Result;

/// The Brotli level of the server: `LEVEL` in `crates/weave/src/compressed.rs`.
pub(crate) const BROTLI_LEVEL: u32 = 6;

/// A browser file over this many bytes with Brotli is over the limit (ADR 0035).
pub(crate) const WARN_ABOVE: u64 = 300_000;

/// The size of a browser file: its bytes, and the bytes with Brotli.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) raw: u64,
    pub(crate) brotli: u64,
}

pub(crate) fn measure(_path: &Path) -> Result<Size> {
    Ok(Size { raw: 0, brotli: 0 })
}

pub(crate) fn line(_size: &Size) -> String {
    String::new()
}

pub(crate) fn warning(_size: &Size) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Size, line, measure, warning};

    const DOCS: &str =
        "https://github.com/chrischeng-c4/weave/blob/main/docs/operations/small-browser-file.md";

    /// The Brotli size with the level of the server and the default window.
    fn reference(bytes: &[u8]) -> u64 {
        let params = brotli::enc::BrotliEncoderParams {
            quality: 6,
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
            brotli: 129_835,
        };
        assert_eq!(
            line(&size),
            "browser file: raw 370314 bytes, brotli level 6 129835 bytes"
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
