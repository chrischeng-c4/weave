//! The version of the app that the server tells its pages (ADR 0026).

use std::fs::File;
use std::io::{self, Read};
use std::sync::OnceLock;

use sha2::{Digest as _, Sha256};

use crate::{assets, new_version};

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
    pub(crate) fn value(&self, package: &str) -> Result<String, &'static str> {
        match &self.0 {
            Source::Build => {
                // The program is the same for the whole process.
                static PROGRAM: OnceLock<Option<Program>> = OnceLock::new();
                PROGRAM
                    .get_or_init(|| digest(program()))
                    .map(|program| combine(&program, package))
                    .ok_or("the program file cannot be read")
            }
            Source::Text(text) if new_version::valid(text) => Ok(text.clone()),
            Source::Text(_) => Err("its text is not 1 to 64 ASCII letters, digits and `. _ - + :`"),
        }
    }

    /// Whether the text is one of the app, so a wrong one is its mistake.
    pub(crate) fn is_text(&self) -> bool {
        matches!(self.0, Source::Text(_))
    }
}

type Program = [u8; 32];

/// The file of the running program. On Linux this is the file that runs, also
/// after another file took its path.
fn program() -> io::Result<File> {
    if cfg!(target_os = "linux") {
        File::open("/proc/self/exe")
    } else {
        File::open(std::env::current_exe()?)
    }
}

/// The SHA-256 of the program. `None` when it cannot be read.
fn digest(program: io::Result<impl Read>) -> Option<Program> {
    let mut program = program.ok()?;
    let mut hash = Sha256::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        match program.read(&mut part) {
            Ok(0) => return Some(hash.finalize().into()),
            Ok(length) => hash.update(&part[..length]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

fn combine(program: &Program, package: &str) -> String {
    let mut bytes = program.to_vec();
    bytes.extend_from_slice(package.as_bytes());
    assets::content_hash(&bytes)
}

/// The value for a program and a package.
#[cfg(test)]
fn build_value(program: io::Result<impl Read>, package: &str) -> Option<String> {
    digest(program).map(|program| combine(&program, package))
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
