//! The version of the app that the server tells its pages (ADR 0026).

use std::io::Read;

/// The version of an app: see [`crate::App::version`].
#[derive(Clone, Debug)]
pub struct Version(Source);

#[derive(Clone, Debug)]
enum Source {
    Build,
    Text(String),
}

impl Version {
    /// A hash over the program file of the server and the browser package. The
    /// same build on two servers gives the same value. It does not change with
    /// content that the server reads while it runs: use [`Version::new`] then.
    ///
    /// The file is read when the app becomes a router, one time in a process.
    #[must_use]
    pub fn build() -> Self {
        Self(Source::Build)
    }

    /// A text of the app, for example `2026-12-20.3`: 1 to 64 ASCII letters,
    /// digits and `. _ - + :`. Another text turns the version off, with a
    /// message on standard error.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self(Source::Text(text.into()))
    }

    /// The text of the version, or why there is none. `package` is the hash
    /// folder of the browser package, or empty.
    pub(crate) fn value(&self, _package: &str) -> Result<String, String> {
        match &self.0 {
            Source::Build => Err("not yet".to_owned()),
            Source::Text(text) => Err(text.clone()),
        }
    }
}

/// The hash of the program and the package. `None` when the program cannot be
/// read.
fn build_value(_program: std::io::Result<impl Read>, _package: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read};

    use super::build_value;

    fn value(program: &[u8], package: &str) -> Option<String> {
        build_value(Ok(program), package)
    }

    #[test]
    fn the_same_program_and_package_give_the_same_value() {
        let first = value(b"program", "0123456789abcdef").expect("a value");
        assert_eq!(value(b"program", "0123456789abcdef"), Some(first.clone()));
        assert_eq!(first.len(), 16);
        assert!(
            first
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );
    }

    #[test]
    fn another_program_or_package_gives_another_value() {
        let base = value(b"program", "0123456789abcdef");
        assert!(base.is_some());
        assert_ne!(value(b"programm", "0123456789abcdef"), base);
        assert_ne!(value(b"program", "fedcba9876543210"), base);
        assert_ne!(value(b"program", ""), base);
    }

    #[test]
    fn a_program_that_cannot_be_read_has_no_value() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken"))
            }
        }
        assert!(value(b"program", "").is_some());
        assert_eq!(build_value(Ok(Broken), ""), None);
        let missing: io::Result<Broken> = Err(io::Error::other("no file"));
        assert_eq!(build_value(missing, ""), None);
    }
}
