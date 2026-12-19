//! Read a `multipart/form-data` body that is already in memory (ADR 0016).

use std::convert::Infallible;

use axum::body::Bytes;
use axum::http::StatusCode;
use axum::http::header::CONTENT_DISPOSITION;
use futures_util::stream;
use memchr::memmem::{self, Finder};
use multer::{Field, Multipart};

use crate::page::{Form, UploadedFile};

/// Why a body is not passed to the action. The texts are fixed: they hold
/// nothing that the client sent.
pub(super) type Refusal = (StatusCode, &'static str);

const INVALID: Refusal = (
    StatusCode::BAD_REQUEST,
    "400: the body is not valid multipart/form-data\n",
);

/// The most bytes of the header block of one part, with its empty line. multer
/// has no such limit, and it keeps several copies of what a header holds.
const HEADER_LIMIT: usize = 16 * 1024;

/// The boundary of a `content-type`, of 1 to 70 bytes as RFC 2046 says.
pub(super) fn boundary(content_type: &str) -> Result<String, Refusal> {
    multer::parse_boundary(content_type)
        .ok()
        .filter(|boundary| (1..=70).contains(&boundary.len()))
        .ok_or(INVALID)
}

/// The fields and the files of a body. The bytes of a file are a part of one
/// buffer, so they are not copied again.
pub(super) async fn parse(
    body: Bytes,
    boundary: String,
    file_limit: Option<usize>,
    part_limit: usize,
) -> Result<Form, Refusal> {
    let delimiter = format!("\r\n--{boundary}");
    let mut headers = Headers::new(body.clone(), &delimiter);
    let body = stream::once(std::future::ready(Ok::<_, Infallible>(body)));
    let mut parts = Multipart::new(body, boundary);
    let mut form = Form::default();
    let mut count = 0;
    loop {
        // Before multer reads the headers of the next part.
        headers.check_next()?;
        let Some(field) = parts.next_field().await.map_err(|_| INVALID)? else {
            break;
        };
        if count == part_limit {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                "413: the form has too many parts\n",
            ));
        }
        count += 1;
        let (name, file_name) = disposition(&field)?;
        let content_type = field
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let limit = file_name.as_ref().and(file_limit);
        let bytes = read(field, limit).await?;
        match file_name {
            // A file input that the user left empty.
            Some(file_name) if file_name.is_empty() && bytes.is_empty() => {}
            Some(file_name) => {
                let file = UploadedFile {
                    file_name,
                    content_type,
                    bytes,
                };
                form.files.push((name, file));
            }
            None => {
                let value = std::str::from_utf8(&bytes)
                    .map_err(|_| (StatusCode::BAD_REQUEST, "400: a text field is not UTF-8\n"))?;
                form.fields.push((name, value.to_owned()));
            }
        }
    }
    Ok(form)
}

/// The data of one part. The limit is checked before anything is copied.
async fn read(mut field: Field<'_>, limit: Option<usize>) -> Result<Bytes, Refusal> {
    let mut chunks = Vec::new();
    let mut size = 0;
    while let Some(chunk) = field.chunk().await.map_err(|_| INVALID)? {
        size += chunk.len();
        if limit.is_some_and(|limit| size > limit) {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "413: a file is too large\n"));
        }
        chunks.push(chunk);
    }
    // The body is one buffer, so a part is one chunk.
    Ok(match chunks.len() {
        1 => chunks.swap_remove(0),
        _ => chunks.concat().into(),
    })
}

/// The header blocks of a body, found the way multer finds them. It reads the
/// body one time.
struct Headers<'a> {
    body: Bytes,
    /// Where the search goes on.
    at: usize,
    /// `\r\n--boundary`, which ends the data of a part.
    delimiter: Finder<'a>,
    first: bool,
}

impl<'a> Headers<'a> {
    fn new(body: Bytes, delimiter: &'a str) -> Self {
        Self {
            body,
            at: 0,
            delimiter: Finder::new(delimiter),
            first: true,
        }
    }

    /// Checks the size of the header block of the next part, if there is one.
    fn check_next(&mut self) -> Result<(), Refusal> {
        let rest = &self.body[self.at..];
        // The first boundary can be at the start of the body, without the
        // line break, and it can follow a preamble.
        let found = if std::mem::take(&mut self.first) {
            let boundary = &self.delimiter.needle()[2..];
            memmem::find(rest, boundary).map(|start| start + boundary.len())
        } else {
            self.delimiter
                .find(rest)
                .map(|start| start + self.delimiter.needle().len())
        };
        let mut rest = &rest[found.ok_or(INVALID)?..];
        if rest.starts_with(b"--") {
            return Ok(());
        }
        while let [b' ' | b'\t', after @ ..] = rest {
            rest = after;
        }
        let rest = rest.strip_prefix(b"\r\n").ok_or(INVALID)?;
        let block = &rest[..rest.len().min(HEADER_LIMIT)];
        let length = memmem::find(block, b"\r\n\r\n").ok_or(INVALID)? + 4;
        self.at = self.body.len() - rest.len() + length;
        Ok(())
    }
}

/// The `name` and the `filename` of a part. multer searches the header for
/// them, also inside quoted values. So the header is read again with its
/// quotes, and a part that the two read differently is refused.
fn disposition(field: &Field<'_>) -> Result<(String, Option<String>), Refusal> {
    let (name, file_name) = field
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|value| parameters(value.as_bytes()))
        .ok_or(INVALID)?;
    match name {
        Some(name)
            if field.name() == Some(name.as_str()) && field.file_name() == file_name.as_deref() =>
        {
            Ok((name, file_name))
        }
        _ => Err(INVALID),
    }
}

/// `None` when a quoted value does not end, when `name` or `filename` is there
/// twice, when one of them is not UTF-8, and for `filename*`.
fn parameters(value: &[u8]) -> Option<(Option<String>, Option<String>)> {
    let (mut name, mut file_name) = (None, None);
    // The first piece is the type, `form-data`.
    let mut rest = value;
    while let Some(end) = rest.iter().position(|&byte| byte == b';' || byte == b'=') {
        let (key, after) = (rest[..end].trim_ascii(), &rest[end + 1..]);
        if rest[end] == b';' {
            rest = after;
            continue;
        }
        let after = after.trim_ascii_start();
        let (content, next) = if let Some(quoted) = after.strip_prefix(b"\"") {
            // As multer: a quote after `\` does not end the value.
            let end = (0..quoted.len())
                .find(|&i| quoted[i] == b'"' && (i == 0 || quoted[i - 1] != b'\\'))?;
            let next = quoted[end + 1..].trim_ascii_start();
            if !next.is_empty() && !next.starts_with(b";") {
                return None;
            }
            (&quoted[..end], next)
        } else {
            let end = after.iter().position(|&byte| byte == b';');
            let end = end.unwrap_or(after.len());
            (after[..end].trim_ascii_end(), &after[end..])
        };
        let slot = if key.eq_ignore_ascii_case(b"name") {
            Some(&mut name)
        } else if key.eq_ignore_ascii_case(b"filename") {
            Some(&mut file_name)
        } else if key.eq_ignore_ascii_case(b"filename*") {
            return None;
        } else {
            None
        };
        if let Some(slot) = slot {
            let content = std::str::from_utf8(content).ok()?.replace("\\\"", "\"");
            if slot.replace(content).is_some() {
                return None;
            }
        }
        // Past the `;`.
        rest = next.get(1..).unwrap_or_default();
    }
    Some((name, file_name))
}
