//! `/robots.txt`: what a crawler may fetch.

use std::fmt::Write;

use crate::url;

/// The rules of `/robots.txt`. Give it to [`crate::Site::robots`].
///
/// The rules before [`Robots::user_agent`] are for every crawler (`*`). Each
/// [`Robots::user_agent`] starts a group for one crawler, and the rules after
/// it go to that group until the next one.
///
/// A rule stops a crawler from fetching a path. It does not remove the URL from
/// search results: for that, the crawler must fetch the page and see
/// [`crate::Metadata::noindex`].
///
/// ```
/// let robots = weave::Robots::new()
///     .disallow("/search")
///     .allow("/search/help")
///     .user_agent("GPTBot")
///     .disallow("/");
/// ```
#[derive(Clone)]
pub struct Robots {
    groups: Vec<Group>,
    /// The group of the next rule. `None` after a user agent that is not valid.
    current: Option<usize>,
}

/// The rules for one crawler.
#[derive(Clone)]
struct Group {
    agent: String,
    rules: Vec<(&'static str, String)>,
}

impl Default for Robots {
    fn default() -> Self {
        Self {
            groups: vec![Group {
                agent: "*".to_owned(),
                rules: Vec::new(),
            }],
            current: Some(0),
        }
    }
}

impl Robots {
    /// No rules: a crawler may fetch everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allows the paths that start with `path`. `*` stands for any text.
    #[must_use]
    pub fn allow(self, path: &str) -> Self {
        self.rule("Allow", path)
    }

    /// Forbids the paths that start with `path`. `*` stands for any text.
    #[must_use]
    pub fn disallow(self, path: &str) -> Self {
        self.rule("Disallow", path)
    }

    /// Starts the group of the crawler `agent`, for example `GPTBot`: the
    /// rules after it apply to that crawler only. A crawler that has its own
    /// group does not read the group `*`. A name that is already used goes
    /// back to its group.
    ///
    /// A name is letters, digits, `-`, `_` or `.`, or `*`. Another name is not
    /// written, and the rules after it are not written either, until the next
    /// valid name.
    #[must_use]
    pub fn user_agent(mut self, agent: &str) -> Self {
        if !valid_agent(agent) {
            eprintln!(
                "weave: robots.txt: the User-agent {agent:?} is not written, \
                 so its rules are not written either"
            );
            self.current = None;
            return self;
        }
        let existing = self
            .groups
            .iter()
            .position(|group| group.agent.eq_ignore_ascii_case(agent));
        let index = existing.unwrap_or_else(|| {
            self.groups.push(Group {
                agent: agent.to_owned(),
                rules: Vec::new(),
            });
            self.groups.len() - 1
        });
        self.current = Some(index);
        self
    }

    fn rule(mut self, kind: &'static str, path: &str) -> Self {
        let Some(index) = self.current else {
            eprintln!(
                "weave: robots.txt: the rule {kind} {path:?} is not written, \
                 because its User-agent is not valid"
            );
            return self;
        };
        // A line break would add a line, and `#` starts a comment.
        if path.contains(|c: char| c == '#' || c.is_control()) {
            eprintln!("weave: robots.txt: the rule {kind} {path:?} is not written");
        } else {
            self.groups[index].rules.push((kind, url::encode(path)));
        }
        self
    }

    /// The file, with the URL of the sitemap when the site has one.
    pub(crate) fn text(&self, sitemap: Option<&str>) -> String {
        let mut text = String::new();
        for (index, group) in self.groups.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            let _ = writeln!(text, "User-agent: {}", group.agent);
            for (kind, path) in &group.rules {
                let _ = writeln!(text, "{kind}: {path}");
            }
            if group.rules.is_empty() {
                text.push_str("Disallow:\n");
            }
        }
        if let Some(sitemap) = sitemap {
            let _ = writeln!(text, "\nSitemap: {sitemap}");
        }
        text
    }
}

/// A crawler name is one token: no space, no line break, no `#`.
fn valid_agent(agent: &str) -> bool {
    agent == "*"
        || (!agent.is_empty()
            && agent
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))
}
