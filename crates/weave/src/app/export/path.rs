//! The file name of a URL path.

use percent_encoding::percent_decode_str;

/// The longest name of a file or a folder, in bytes.
pub(super) const NAME_LIMIT: usize = 255;

/// The parts of the file name of `path`, decoded. `/` has no part. The error
/// says why the path cannot be a file.
pub(super) fn parts(path: &str) -> Result<Vec<String>, &'static str> {
    let Some(rest) = path.strip_prefix('/') else {
        return Err("it does not start with `/`");
    };
    check(path)?;
    if rest.is_empty() {
        return Ok(Vec::new());
    }
    rest.split('/')
        .map(|part| {
            let mut bytes = part.split('%');
            bytes.next();
            let hex =
                |rest: &str| rest.len() >= 2 && rest.bytes().take(2).all(|b| b.is_ascii_hexdigit());
            if !bytes.all(hex) {
                return Err("a `%` has no two hex digits after it");
            }
            let name = percent_decode_str(part)
                .decode_utf8()
                .map_err(|_| "it is not UTF-8")?;
            check(&name)?;
            match name.as_ref() {
                "" => Err("it has an empty part"),
                "." | ".." => Err("it has a part `.` or `..`"),
                name if name.starts_with('.') => Err("a part starts with `.`"),
                name if name.contains('/') => Err("it has an encoded `/`"),
                name if name.len() > NAME_LIMIT => Err("a part is longer than 255 bytes"),
                name => Ok(name.to_owned()),
            }
        })
        .collect()
}

/// The characters that no path and no name has.
fn check(text: &str) -> Result<(), &'static str> {
    if text.contains('\\') {
        Err("it has a `\\`")
    } else if text.contains(char::is_control) {
        Err("it has a control character")
    } else if text.contains(['?', '#']) {
        Err("it has a `?` or a `#`")
    } else {
        Ok(())
    }
}
