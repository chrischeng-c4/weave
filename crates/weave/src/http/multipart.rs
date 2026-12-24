//! The parts of a `multipart/form-data` body, and the files in them.

use std::fmt;
use std::sync::Arc;

/// The body of [`Request::multipart`](super::Request::multipart): text fields
/// and files, in the order in which they were added. A name can come more than
/// once.
///
/// ```
/// use weave::http::{File, Multipart, Request};
///
/// let photo = File::new("tea.png", "image/png", vec![137, 80, 78, 71]);
/// let form = Multipart::new().text("album", "tea").file("photo", photo);
/// let request = Request::post("/api/photos").multipart(form);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[must_use = "a form does nothing until `Request::multipart`"]
pub struct Multipart {
    pub(super) parts: Vec<(String, Part)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Text(String),
    File(File),
}

impl Multipart {
    /// A form without parts.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a text field. The browser sends the end of a line as CRLF, as for
    /// each form.
    pub fn text(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.parts.push((name.into(), Part::Text(value.into())));
        self
    }

    /// Adds a file.
    pub fn file(mut self, name: impl Into<String>, file: File) -> Self {
        self.parts.push((name.into(), Part::File(file)));
        self
    }
}

/// A file to send, from bytes or, in the browser, one that the user chose. It
/// can be the input of a [`write`](crate::write()).
///
/// In the browser, `File::from` takes a `web_sys::File`. Its bytes stay
/// outside of the memory of the island. Two of them are equal only when they
/// are the same object of the browser: the same file chosen again is another
/// one.
///
/// A clone does not copy the bytes.
#[derive(Clone, PartialEq)]
pub struct File {
    file_name: String,
    content_type: String,
    pub(super) data: Data,
}

#[derive(Clone, PartialEq)]
pub(super) enum Data {
    /// Shared, so that a clone of the file does not copy them.
    Bytes(Arc<Vec<u8>>),
    #[cfg(target_arch = "wasm32")]
    Chosen(web_sys::File),
}

impl File {
    /// A file with these bytes. The browser writes the content type in lower
    /// case. It writes `application/octet-stream` for an empty one, and for one
    /// with a character that is not visible ASCII or a space.
    #[must_use]
    pub fn new(
        file_name: impl Into<String>,
        content_type: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
    ) -> Self {
        Self {
            file_name: file_name.into(),
            content_type: content_type.into(),
            data: Data::Bytes(Arc::new(bytes.into())),
        }
    }

    /// The name of the file, without a folder when the user chose it.
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// The content type. For a file that the user chose, the browser takes it
    /// from the name, and it is empty when the browser does not know it.
    #[must_use]
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    /// The number of bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        match &self.data {
            Data::Bytes(bytes) => bytes.len() as u64,
            // The browser gives a whole number below 2^53.
            #[cfg(target_arch = "wasm32")]
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Data::Chosen(file) => file.size() as u64,
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl From<web_sys::File> for File {
    fn from(file: web_sys::File) -> Self {
        Self {
            file_name: file.name(),
            content_type: file.type_(),
            data: Data::Chosen(file),
        }
    }
}

/// The size, not the content.
impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("File")
            .field("file_name", &self.file_name)
            .field("content_type", &self.content_type)
            .field("size", &self.size())
            .finish()
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use wasm_bindgen::JsValue;
    use web_sys::{Blob, BlobPropertyBag, FormData};

    use super::{Data, Multipart, Part};

    impl Multipart {
        /// The form for a `fetch`, which writes the text and the boundary.
        pub(in crate::http) fn into_form_data(self) -> Result<FormData, JsValue> {
            let form = FormData::new()?;
            for (name, part) in self.parts {
                match part {
                    Part::Text(value) => form.append_with_str(&name, &value)?,
                    Part::File(file) => {
                        let blob = file.data.blob(&file.content_type)?;
                        form.append_with_blob_and_filename(&name, &blob, &file.file_name)?;
                    }
                }
            }
            Ok(form)
        }
    }

    impl Data {
        fn blob(&self, content_type: &str) -> Result<Blob, JsValue> {
            match self {
                Self::Bytes(bytes) => {
                    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes.as_slice()));
                    let options = BlobPropertyBag::new();
                    options.set_type(content_type);
                    Blob::new_with_u8_array_sequence_and_options(&parts, &options)
                }
                Self::Chosen(file) => Ok(file.clone().into()),
            }
        }
    }
}
