//! Read a `multipart/form-data` body that is already in memory (ADR 0016).

use std::convert::Infallible;

use axum::body::Bytes;
use axum::http::StatusCode;
use axum::http::header::CONTENT_DISPOSITION;
use futures_util::stream;
use multer::{Field, Multipart};

use crate::page::{Form, UploadedFile};

/// Why a body is not passed to the action. The texts are fixed: they hold
/// nothing that the client sent.
pub(super) type Refusal = (StatusCode, &'static str);

const INVALID: Refusal = (
    StatusCode::BAD_REQUEST,
    "400: the body is not valid multipart/form-data\n",
);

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
    let body = stream::once(std::future::ready(Ok::<_, Infallible>(body)));
    let mut parts = Multipart::new(body, boundary);
    let mut form = Form::default();
    let mut count = 0;
    while let Some(field) = parts.next_field().await.map_err(|_| INVALID)? {
        if count == part_limit {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                "413: the form has too many parts\n",
            ));
        }
        count += 1;
        let name = field.name().ok_or(INVALID)?.to_owned();
        let file_name = field.file_name().map(str::to_owned);
        // multer gives no file name when it cannot read one. Such a part must
        // not count as a text field.
        if file_name.is_none() && has_file_name(&field) {
            return Err(INVALID);
        }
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

/// Whether the `content-disposition` of a part has a `filename` parameter,
/// outside a quoted value.
fn has_file_name(field: &Field<'_>) -> bool {
    let Some(value) = field.headers().get(CONTENT_DISPOSITION) else {
        return false;
    };
    let mut quoted = false;
    value
        .as_bytes()
        .split(|&byte| {
            quoted ^= byte == b'"';
            byte == b';' && !quoted
        })
        .any(|parameter| {
            let parameter = parameter.trim_ascii_start();
            parameter
                .get(..8)
                .is_some_and(|name| name.eq_ignore_ascii_case(b"filename"))
        })
}
