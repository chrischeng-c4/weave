//! The rules that turn a file name into a part of a URL.

/// One part of a route path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// A fixed part: the file `about.rs` gives `about`.
    Static(String),
    /// A parameter: the file `[slug].rs` gives the parameter `slug`.
    Param(String),
    /// The rest of the path: the file `[...rest].rs` gives the parameter `rest`.
    CatchAll(String),
}

impl Segment {
    /// The name of the Rust module for this part. A parameter gets the prefix
    /// `p_` and a catch-all gets `r_`, because `[`, `]` and `.` cannot be in a
    /// module name.
    pub fn module(&self) -> String {
        match self {
            Segment::Static(name) => name.replace('-', "_"),
            Segment::Param(name) => format!("p_{name}"),
            Segment::CatchAll(name) => format!("r_{name}"),
        }
    }
}

/// Reads the name of a file (without `.rs`) or of a folder.
///
/// # Errors
///
/// Returns a message when the name cannot be a part of a route.
pub fn segment(name: &str) -> Result<Segment, String> {
    if let Some(parameter) = name
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        if let Some(rest) = parameter.strip_prefix("...") {
            if is_identifier(rest) {
                return Ok(Segment::CatchAll(rest.to_owned()));
            }
        } else if is_identifier(parameter) {
            return Ok(Segment::Param(parameter.to_owned()));
        }
        return Err(format!(
            "`{name}`: the name of a parameter must be a Rust identifier, for example `[slug]` or `[...rest]`"
        ));
    }
    let is_plain = name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '-');
    let starts_with_letter = name
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic());
    if is_plain && starts_with_letter {
        Ok(Segment::Static(name.to_owned()))
    } else {
        Err(format!(
            "`{name}`: a route name starts with a letter and has only letters, digits, `_` and `-`"
        ))
    }
}

/// The axum pattern of a route file. `folders` are the folders below
/// `src/routes`; `file` is the file name without `.rs`.
///
/// `index` gives the path of its folder: `blog/index.rs` is `/blog`.
/// `[...rest]` takes the rest of the path: `docs/[...rest].rs` is `/docs/{*rest}`.
///
/// # Errors
///
/// Returns a message when a name cannot be a part of a route, or when a
/// folder is a catch-all.
pub fn pattern(folders: &[&str], file: &str) -> Result<String, String> {
    let (path, _) = page_route(folders, file)?;
    Ok(path)
}

/// The scanner needs both the URL pattern and the segment naming the Rust module.
/// Parse the file once so both always use the same interpretation.
pub(crate) fn page_route(folders: &[&str], file: &str) -> Result<(String, Segment), String> {
    let mut parts = Vec::new();
    for folder in folders {
        let part = segment(folder)?;
        if matches!(part, Segment::CatchAll(_)) {
            return Err(format!(
                "`{folder}`: a catch-all must be the last part of a route, so it must be a file"
            ));
        }
        parts.push(part);
    }
    let leaf = segment(file)?;
    let tail = (file != "index").then_some(&leaf);
    let mut pattern = String::new();
    for part in parts.iter().chain(tail) {
        pattern.push('/');
        match part {
            Segment::Static(name) => pattern.push_str(name),
            Segment::Param(name) => {
                pattern.push('{');
                pattern.push_str(name);
                pattern.push('}');
            }
            Segment::CatchAll(name) => {
                pattern.push_str("{*");
                pattern.push_str(name);
                pattern.push('}');
            }
        }
    }
    if pattern.is_empty() {
        pattern.push('/');
    }
    Ok((pattern, leaf))
}

pub(crate) fn is_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
        && name != "_"
}

#[cfg(test)]
mod tests {
    use super::{Segment, pattern, segment};

    #[test]
    fn index_is_the_root() {
        assert_eq!(pattern(&[], "index").as_deref(), Ok("/"));
    }

    #[test]
    fn a_file_is_one_part() {
        assert_eq!(pattern(&[], "about").as_deref(), Ok("/about"));
    }

    #[test]
    fn a_folder_index_is_the_folder() {
        assert_eq!(pattern(&["blog"], "index").as_deref(), Ok("/blog"));
    }

    #[test]
    fn brackets_make_a_parameter() {
        assert_eq!(pattern(&["blog"], "[slug]").as_deref(), Ok("/blog/{slug}"));
        assert_eq!(
            pattern(&["[user]"], "posts").as_deref(),
            Ok("/{user}/posts")
        );
    }

    #[test]
    fn catch_all_is_the_last_part() {
        assert_eq!(
            pattern(&["docs"], "[...rest]").as_deref(),
            Ok("/docs/{*rest}")
        );
        assert_eq!(pattern(&[], "[...all]").as_deref(), Ok("/{*all}"));
        assert!(pattern(&["[...rest]"], "index").is_err());
        assert!(segment("[...]").is_err());
        assert_eq!(
            segment("[...rest]").map(|part| part.module()).as_deref(),
            Ok("r_rest")
        );
    }

    #[test]
    fn a_parameter_module_has_a_prefix() {
        assert_eq!(
            segment("[slug]").map(|part| part.module()).as_deref(),
            Ok("p_slug")
        );
        assert_eq!(
            segment("my-page").map(|part| part.module()).as_deref(),
            Ok("my_page")
        );
    }

    #[test]
    fn bad_names_are_errors() {
        assert!(segment("[a-b]").is_err());
        assert!(segment("a b").is_err());
        assert!(segment("1st").is_err());
        assert!(segment("").is_err());
        assert_eq!(segment("ok_1"), Ok(Segment::Static("ok_1".to_owned())));
    }
}
