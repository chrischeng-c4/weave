//! The frame of a page: which pages fit into one shell (ADR 0031, decisions 5
//! and 6). A page has it when its layout has `<main data-weave-shell="name">`.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use weave_view::{Rendered, Shell, Tag};

use crate::assets::content_hash;

/// What the server adds to the frame, beside the page.
pub(crate) struct Server<'a> {
    /// It says which app on the origin the page is of.
    pub(crate) base_path: &'a str,
    /// The HMAC of the session of the request.
    pub(crate) session: Option<[u8; 32]>,
    /// The text of the script of weave.
    pub(crate) script: Option<&'static str>,
    /// The script that loads the browser package: it has the address.
    pub(crate) loader: Option<String>,
    pub(crate) version: Option<&'a str>,
    /// The build of the development mode.
    pub(crate) dev: Option<&'a str>,
}

/// The hash of values that JSON keeps apart.
fn hash(value: impl Serialize) -> String {
    content_hash(&serde_json::to_vec(&value).expect("texts and lists are JSON"))
}

fn parts(tags: &[Tag]) -> Vec<impl Serialize + '_> {
    tags.iter()
        .map(|tag| (tag.name, &tag.attrs, &tag.text))
        .collect()
}

/// Writes the shell key and the frame on the marked `<main>`, when the page has
/// one. `Err` says why the page has no frame: it gets only the key then.
pub(crate) fn mark<'a>(
    rendered: &mut Rendered,
    shell: &Shell,
    refused: Option<&str>,
    changed: Option<Option<[u8; 32]>>,
    server: impl FnOnce() -> Server<'a>,
) -> Result<(), String> {
    let Some(region) = &shell.region else {
        return Ok(());
    };
    let server = server();
    let of = (
        &region.name,
        server.base_path,
        &server.session,
        parts(&shell.document),
    );
    // A response that changes the session has a key that no other page has.
    let key = match changed {
        None => hash(of),
        Some(after) => hash((of, after)),
    };
    let mut text = format!(" data-weave-shell-key=\"{key}\"");
    let result = match (refused, region.unfit) {
        (Some(reason), _) => Err(reason.to_owned()),
        (None, Some(tag)) => Err(format!("its `<main>` has a `<{tag}>`")),
        (None, None) => {
            let frame = hash((
                &key,
                parts(&shell.fixed),
                server.script,
                &server.loader,
                server.version,
                server.dev,
            ));
            text.push_str(&format!(" data-weave-frame=\"{frame}\""));
            Ok(())
        }
    };
    rendered.html.insert_str(region.at, &text);
    for end in [&mut rendered.head_end, &mut rendered.body_end] {
        if let Some(end) = end.as_mut().filter(|end| **end >= region.at) {
            *end += text.len();
        }
    }
    result
}

/// The routes whose page has no frame, each with the reason, for one message for
/// each.
#[derive(Default)]
pub(crate) struct Reported(Mutex<HashSet<(String, String)>>);

impl Reported {
    pub(crate) fn report(&self, route: &str, reason: &str) {
        let mut routes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if routes.insert((route.to_owned(), reason.to_owned())) {
            eprintln!("weave: {route}: the page has no frame, because {reason}");
        }
    }
}
