//! What the browser reported, and the rules for the requests of the page.

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::Value;

/// A request that the page sent.
#[derive(Clone, Debug)]
pub struct Request {
    /// `GET`, `POST` and so on.
    pub method: String,
    /// The full URL, without a fragment.
    pub url: String,
    /// The body of a post.
    pub body: Option<String>,
    /// What asked for it: `Document` for a page load, `XHR` or `Fetch` for a
    /// script (Chromium reports `XHR` also for `fetch`), `Stylesheet`, `Ping`
    /// for a beacon and so on.
    pub kind: String,
    pub(crate) headers: Value,
    /// The id of the request in the events of the browser.
    pub(crate) network_id: String,
}

/// The path of a URL such as `http://host/path?query#fragment`.
fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.find('/').map_or("/", |at| &rest[at..]);
    path.split(['?', '#']).next().unwrap_or(path)
}

impl Request {
    /// Whether it asks for this path, with any query.
    pub(crate) fn is_for(&self, path: &str) -> bool {
        path_of(&self.url) == path
    }

    /// The value of a header. The case of the name does not matter.
    ///
    /// Chromium does not give the headers that its network part adds later, for
    /// example `Host`, `Accept-Language` and `Sec-Fetch-Site`. Firefox does.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .as_object()?
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_str())
    }
}

/// What the browser does with the next posts, or with the next requests to a
/// path.
#[derive(Clone, Debug, Default)]
pub enum PostRule {
    /// The request goes to the server.
    #[default]
    Send,
    /// The request waits until `Page::release_requests`.
    Hold,
    /// The request fails as if the server cannot be reached. Other requests,
    /// such as a GET that follows, still reach the server.
    Fail,
    /// The server does not get the request. The page gets this answer.
    Answer {
        /// The HTTP status.
        status: u16,
        /// An HTML body.
        body: String,
    },
}

/// How a request ended.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum End {
    Done,
    Failed,
    /// The page stopped it.
    Cancelled,
    /// The browser stopped it because the page is gone. Only Firefox says so.
    /// Chromium reports no end for it, except for the load of a frame.
    Left,
}

/// A request that Firefox paused, and that is not in the record yet.
pub(crate) struct Paused {
    pub(crate) event: Value,
    pub(crate) body: Body,
}

pub(crate) enum Body {
    /// The driver asked for it.
    Asked,
    /// Its text, when there is one.
    Is(Option<String>),
    /// The policy blocked the request while the driver asked.
    Blocked,
}

/// What the browser reported.
#[derive(Default)]
pub(crate) struct Record {
    pub(crate) requests: Vec<Request>,
    /// The requests that ended, by their network id.
    pub(crate) ended: HashMap<String, End>,
    /// The requests with an answer that started, by their network id.
    pub(crate) answered: HashSet<String>,
    /// The paused requests of Firefox, in the order of their events. Each one
    /// waits for the ones before it, so that `requests` is in order.
    pub(crate) paused: VecDeque<Paused>,
    pub(crate) console: Vec<String>,
    pub(crate) violations: Vec<String>,
    pub(crate) document_status: Option<u16>,
    /// The frame of the page itself. Only Chromium needs it.
    pub(crate) main_frame: Option<String>,
    /// The load of the next page, by its network id, until its answer comes.
    /// Only Chromium needs it.
    pub(crate) next_page: Option<String>,
    /// The pages that Firefox took from its copy, by their network id. The
    /// server only said that the copy is right.
    pub(crate) copies: HashSet<String>,
    /// The requests that Firefox stopped before their event came, by the first
    /// part of their network id.
    pub(crate) early: HashMap<String, End>,
    /// The requests that a rule of the test failed, by their network id. Firefox
    /// can start one again.
    pub(crate) refused: HashSet<String>,
    /// The window around the page of Firefox.
    pub(crate) window: Option<String>,
    pub(crate) rule: PostRule,
    /// The rules for the paths, for each method.
    pub(crate) paths: HashMap<String, PostRule>,
    pub(crate) held: Vec<String>,
}

impl Record {
    /// Where a new request of Chromium goes in `requests`. Its events of a
    /// request with a body can come after those of the request that follows. The
    /// id has the number of the page and the one of the request, as `7.12`. The
    /// next request of a redirect has the id of the one before, and its place is
    /// the last one.
    pub(crate) fn place_of(&self, id: &str) -> usize {
        fn numbers(id: &str) -> Option<(u64, u64)> {
            let (page, request) = id.split_once('.')?;
            Some((page.parse().ok()?, request.parse().ok()?))
        }
        let end = self.requests.len();
        let Some((page, number)) = numbers(id) else {
            return end;
        };
        if self.requests.iter().any(|sent| sent.network_id == id) {
            return end;
        }
        let is_later = |sent: &&Request| {
            numbers(&sent.network_id).is_some_and(|(of, at)| of == page && at > number)
        };
        end - self.requests.iter().rev().take_while(is_later).count()
    }

    /// What happens to a request. A rule for the path comes first.
    pub(crate) fn rule_for(&self, method: &str, url: &str) -> PostRule {
        match self.paths.get(path_of(url)) {
            Some(rule) => rule.clone(),
            None if method == "POST" => self.rule.clone(),
            None => PostRule::Send,
        }
    }

    /// Removes the rules, and gives the ids of the held requests.
    pub(crate) fn release(&mut self) -> Vec<String> {
        self.rule = PostRule::Send;
        self.paths.clear();
        std::mem::take(&mut self.held)
    }

    /// The requests that the page stopped, in the order in which it sent them.
    pub(crate) fn cancelled(&self) -> Vec<Request> {
        let sent = self.requests.iter().enumerate();
        sent.filter(|(at, request)| {
            !self.is_redirected(*at) && self.ended.get(&request.network_id) == Some(&End::Cancelled)
        })
        .map(|(_, request)| request.clone())
        .collect()
    }

    /// Whether the answer of this request was a redirect. The hops of a
    /// redirect have one network id, and its events are about the last one.
    fn is_redirected(&self, at: usize) -> bool {
        let id = &self.requests[at].network_id;
        let mut later = self.requests[at + 1..].iter();
        !id.is_empty() && later.any(|later| later.network_id == *id)
    }

    /// One line for each request: method, URL and how far it got. A request
    /// that still sends its answer, such as an event stream, is not finished.
    pub(crate) fn request_lines(&self) -> Vec<String> {
        self.requests
            .iter()
            .enumerate()
            .map(|(at, request)| {
                let state = match self.ended.get(&request.network_id) {
                    _ if self.is_redirected(at) => "redirected",
                    Some(End::Done) => "done",
                    Some(End::Failed) => "failed",
                    Some(End::Cancelled) => "cancelled",
                    Some(End::Left) | None => "not finished",
                };
                format!("{} {} ({state})", request.method, request.url)
            })
            .collect()
    }

    /// The record as text for a failure.
    pub(crate) fn report(&self) -> String {
        let requests = self.request_lines();
        format!(
            "status: {:?}\nrequests: {requests:?}\nconsole: {:?}\nviolations: {:?}",
            self.document_status, self.console, self.violations
        )
    }
}
