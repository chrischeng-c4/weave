//! The type and the size of an icon file (ADR 0025). The file is input that
//! nobody checked: only a regular file is opened, and only its two ends are
//! read.

use std::fs::File;
use std::io::{Read, Seek as _, SeekFrom};
use std::path::Path;

use percent_encoding::percent_decode_str;

use crate::assets;

/// How many bytes at the start of a file are read.
const START: u64 = 4096;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The length and the name of the first chunk.
const HEADER: &[u8] = b"\0\0\0\x0dIHDR";

/// The last chunk of each PNG.
const END: [u8; 12] = *b"\0\0\0\0IEND\xae\x42\x60\x82";

/// The signature, the whole `IHDR` chunk and the `IEND` chunk.
const SHORTEST: u64 = 8 + 25 + 12;

pub(crate) enum Image {
    Png { width: u32, height: u32 },
    Svg,
}

/// The image of the URL path `path` below `public_dir`, or what is wrong with
/// it, as the end of a sentence about the icon.
pub(crate) fn read(public_dir: &Path, path: &str) -> Result<Image, &'static str> {
    const MISSING: &str = "is not a file of the public folder, or it cannot be read";
    if path.starts_with("//") || path.contains(['?', '#']) {
        return Err(MISSING);
    }
    let name = path.strip_prefix('/').ok_or(MISSING)?;
    let name = percent_decode_str(name)
        .decode_utf8()
        .map_err(|_| MISSING)?;
    let file = assets::public_path(public_dir, &name).ok_or(MISSING)?;
    // Opening a pipe would block.
    if !std::fs::metadata(&file).is_ok_and(|metadata| metadata.is_file()) {
        return Err(MISSING);
    }
    // The server picks the `content-type` by these exact endings.
    let png = match file.extension().and_then(|extension| extension.to_str()) {
        Some("png") => true,
        Some("svg") => false,
        _ => return Err("has a name that does not end in .png or .svg"),
    };
    let mut file = File::open(file).map_err(|_| MISSING)?;
    let mut start = Vec::new();
    (&mut file)
        .take(START)
        .read_to_end(&mut start)
        .map_err(|_| MISSING)?;
    if !png {
        return is_svg(&start)
            .then_some(Image::Svg)
            .ok_or("is not an SVG image");
    }
    if !start.starts_with(SIGNATURE) {
        return Err("is not a PNG image");
    }
    size(&mut file, &start)
        .map(|(width, height)| Image::Png { width, height })
        .ok_or("is not a complete PNG image")
}

/// The width and the height of a PNG that has its first and its last chunk.
fn size(file: &mut File, start: &[u8]) -> Option<(u32, u32)> {
    if start.get(8..16)? != HEADER || file.metadata().ok()?.len() < SHORTEST {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(start.get(at..at + 4)?.try_into().ok()?));
    let (width, height) = (number(16)?, number(20)?);
    let mut end = [0; END.len()];
    file.seek(SeekFrom::End(-(END.len() as i64))).ok()?;
    file.read_exact(&mut end).ok()?;
    (width > 0 && height > 0 && end == END).then_some((width, height))
}

/// Whether the first element of `start` is `<svg>`.
fn is_svg(start: &[u8]) -> bool {
    let mut rest = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
    loop {
        rest = rest.trim_ascii_start();
        let end: &[u8] = if rest.starts_with(b"<?") {
            b"?>"
        } else if rest.starts_with(b"<!--") {
            b"-->"
        } else if rest.starts_with(b"<!") {
            b">"
        } else {
            break;
        };
        let Some(at) = rest.windows(end.len()).position(|window| window == end) else {
            return false;
        };
        rest = &rest[at + end.len()..];
    }
    rest.strip_prefix(b"<svg")
        .and_then(|after| after.first())
        .is_some_and(|next| next.is_ascii_whitespace() || matches!(next, b'>' | b'/'))
}
