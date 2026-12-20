//! Which pages a static export has.

use std::collections::HashSet;
use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;

use super::super::{App, deadline};
use super::{Job, Kind, path};
use crate::static_site::Provider;
use crate::{base_path, url};

/// The paths of `entries`, within the time limit of the app.
async fn entries(app: &App, providers: &[Provider], problems: &mut Vec<String>) -> Vec<String> {
    let until = deadline(app.timeout);
    let mut found = Vec::new();
    for provider in providers {
        let run = AssertUnwindSafe(async { provider().await }).catch_unwind();
        let done = match until {
            Some(until) => tokio::time::timeout_at(until, run).await,
            None => Ok(run.await),
        };
        match done {
            Ok(Ok(Ok(paths))) => found.extend(paths),
            Ok(Ok(Err(error))) => problems.push(format!("entries: {error}")),
            Ok(Err(_)) => problems.push("entries: the function panicked".to_owned()),
            Err(_) => problems.push("entries: the function did not finish in time".to_owned()),
        }
    }
    found
}

struct Pages<'a> {
    jobs: Vec<Job>,
    seen: HashSet<String>,
    prefix: &'a str,
    html_files: bool,
    problems: &'a mut Vec<String>,
}

impl Pages<'_> {
    fn problem(&mut self, path: &str, text: &str) {
        let line = format!("{}: {text}", path.escape_debug());
        if !self.problems.contains(&line) {
            self.problems.push(line);
        }
    }

    /// Adds the page at `path`, one time.
    fn add(&mut self, path: &str, action: bool) {
        let mut file = match path::parts(path) {
            Ok(parts) => parts,
            Err(why) => return self.problem(path, &format!("it cannot be a file: {why}")),
        };
        if action {
            return self.problem(
                path,
                "the page has an action, which needs a server; exclude it",
            );
        }
        let encoded = url::encode(path);
        if !self.seen.insert(encoded.clone()) {
            return;
        }
        match file.pop() {
            Some(last) if self.html_files => file.push(format!("{last}.html")),
            last => {
                file.extend(last);
                file.push("index.html".to_owned());
            }
        }
        self.jobs.push(Job {
            label: path.to_owned(),
            url: base_path::join(self.prefix, &encoded),
            file,
            kind: Kind::Page,
        });
    }
}

/// One job for each page route without a parameter and each entry, without the
/// excluded ones.
pub(super) async fn jobs(app: &App, prefix: &str, problems: &mut Vec<String>) -> Vec<Job> {
    let site = &app.static_site;
    let entries = entries(app, &site.providers, problems).await;

    // The same matcher as the router of axum.
    let mut routes = matchit::Router::new();
    for (index, route) in app.routes.iter().enumerate() {
        // A route that axum refuses panics in the router, with its message.
        let _ = routes.insert(route.path.as_str(), index);
    }
    let excluded: Vec<String> = site.excluded.iter().map(|path| url::encode(path)).collect();
    let mut used = vec![false; excluded.len()];
    let mut exclude = |value: &str| {
        let value = url::encode(value);
        let mut found = false;
        for (excluded, used) in excluded.iter().zip(&mut used) {
            if *excluded == value {
                *used = true;
                found = true;
            }
        }
        found
    };
    let skipped: Vec<bool> = app
        .routes
        .iter()
        .map(|route| exclude(&route.path))
        .collect();

    let mut pages = Pages {
        jobs: Vec::new(),
        seen: HashSet::new(),
        prefix,
        html_files: site.html_files,
        problems,
    };
    let parameter = |index: usize| app.routes[index].path.contains('{');
    for (index, route) in app.routes.iter().enumerate() {
        if !parameter(index) && !skipped[index] {
            pages.add(&route.path, route.action.is_some());
        }
    }
    let mut filled = vec![false; app.routes.len()];
    for entry in &entries {
        let encoded = url::encode(entry);
        let route = routes
            .at(&encoded)
            .ok()
            .map(|found| *found.value)
            .filter(|&index| parameter(index));
        if let Some(index) = route {
            filled[index] = true;
        }
        if exclude(entry) || route.is_some_and(|index| skipped[index]) {
            continue;
        }
        match route {
            Some(index) => pages.add(entry, app.routes[index].action.is_some()),
            None => match path::parts(entry) {
                Ok(_) => pages.problem(entry, "no page route with a parameter matches this entry"),
                Err(why) => pages.problem(entry, &format!("it cannot be a file: {why}")),
            },
        }
    }
    for (index, route) in app.routes.iter().enumerate() {
        if parameter(index) && !skipped[index] && !filled[index] {
            pages.problem(
                &route.path,
                "the route has a parameter and no entry; give entries or exclude it",
            );
        }
    }
    for (value, used) in site.excluded.iter().zip(used) {
        if !used {
            pages.problem(value, "the exclude matches no page");
        }
    }
    pages.jobs
}
