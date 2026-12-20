//! The one watcher of a page. It runs while a signal of [`super::new_version`]
//! is there: it asks while the page is visible, and only [`Watch`] decides when.
//!
//! None of its listeners runs code of the app, so they can be freed at once.
//! The signals are written only from a task of their own.

use std::cell::{Cell, RefCell};

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use weave_reactive::{WriteSignal, on_cleanup};
use web_sys::js_sys::Date;
use web_sys::{
    AbortController, Document, PageTransitionEvent, RequestCache, RequestInit, RequestRedirect,
    Response, VisibilityState, Window,
};

use super::{PATH, Watch, read_answer, valid};
use crate::base_path;

/// How long one question can take.
const TIMEOUT: i32 = 10_000;

/// The listeners and the timer, while a signal is there.
struct Live {
    window: Window,
    document: Document,
    visibility: Closure<dyn FnMut()>,
    shown: Closure<dyn FnMut(PageTransitionEvent)>,
    due: Closure<dyn FnMut()>,
    timer: Option<i32>,
}

impl Live {
    fn new(window: Window, document: Document) -> Self {
        let visibility = Closure::<dyn FnMut()>::new(|| schedule(true));
        let shown = Closure::<dyn FnMut(PageTransitionEvent)>::new(|event: PageTransitionEvent| {
            if event.persisted() {
                schedule(true);
            }
        });
        let _ = document.add_event_listener_with_callback(
            "visibilitychange",
            visibility.as_ref().unchecked_ref(),
        );
        let _ = window.add_event_listener_with_callback("pageshow", shown.as_ref().unchecked_ref());
        Self {
            window,
            document,
            visibility,
            shown,
            due: Closure::new(|| schedule(false)),
            timer: None,
        }
    }

    fn clear(&mut self) {
        if let Some(timer) = self.timer.take() {
            self.window.clear_timeout_with_handle(timer);
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.clear();
        let _ = self.document.remove_event_listener_with_callback(
            "visibilitychange",
            self.visibility.as_ref().unchecked_ref(),
        );
        let _ = self
            .window
            .remove_event_listener_with_callback("pageshow", self.shown.as_ref().unchecked_ref());
    }
}

thread_local! {
    /// Stays when the last signal goes, so a later one does not ask too soon.
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
    static SIGNALS: RefCell<Vec<(u64, WriteSignal<bool>)>> = const { RefCell::new(Vec::new()) };
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

#[allow(clippy::cast_possible_truncation)]
fn now() -> i64 {
    Date::now() as i64
}

/// The version of the page.
fn page_version(document: &Document) -> Option<String> {
    document
        .query_selector("meta[name=\"weave-version\"]")
        .ok()
        .flatten()?
        .get_attribute("content")
        .filter(|version| valid(version))
}

/// Adds a signal to the watcher, until its scope ends.
pub(super) fn join(signal: WriteSignal<bool>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let known = WATCH.with_borrow(|watch| watch.as_ref().map(Watch::certain));
    let certain = if let Some(certain) = known {
        certain
    } else {
        let Some(version) = page_version(&document) else {
            return;
        };
        WATCH.with_borrow_mut(|watch| *watch = Some(Watch::new(version, now())));
        false
    };
    let id = NEXT.get();
    NEXT.set(id + 1);
    SIGNALS.with_borrow_mut(|signals| signals.push((id, signal)));
    on_cleanup(move || leave(id));
    if certain {
        // The island can be hydrating now, and the server wrote `false`.
        let later = Closure::once_into_js(move || tell(id));
        let _ = window.set_timeout_with_callback(later.unchecked_ref());
    } else if LIVE.with_borrow(Option::is_none) {
        let live = Live::new(window, document);
        LIVE.with_borrow_mut(|slot| *slot = Some(live));
        schedule(false);
    }
}

fn leave(id: u64) {
    let none = SIGNALS.with_borrow_mut(|signals| {
        signals.retain(|(other, _)| *other != id);
        signals.is_empty()
    });
    if none {
        stop();
    }
}

fn stop() {
    let live = LIVE.with_borrow_mut(Option::take);
    drop(live);
}

/// Writes `true` into one signal, if its scope is still there.
fn tell(id: u64) {
    let signal = SIGNALS.with_borrow(|signals| {
        let found = signals.iter().find(|(other, _)| *other == id);
        found.map(|(_, signal)| *signal)
    });
    if let Some(signal) = signal {
        signal.set(true);
    }
}

/// Sets the timer for the next question, or asks now.
fn schedule(shown: bool) {
    let ask = LIVE.with_borrow_mut(|live| {
        let Some(live) = live else {
            return false;
        };
        live.clear();
        if live.document.visibility_state() != VisibilityState::Visible {
            return false;
        }
        let wait =
            WATCH.with_borrow(|watch| watch.as_ref().and_then(|watch| watch.wait(now(), shown)));
        match wait {
            None => false,
            Some(0) => true,
            Some(wait) => {
                live.timer = live
                    .window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                        live.due.as_ref().unchecked_ref(),
                        i32::try_from(wait).unwrap_or(i32::MAX),
                    )
                    .ok();
                false
            }
        }
    });
    if ask {
        WATCH.with_borrow_mut(|watch| {
            if let Some(watch) = watch {
                watch.ask(now());
            }
        });
        spawn_local(async {
            let answer = fetch().await;
            answered(answer.as_deref());
        });
    }
}

fn answered(answer: Option<&str>) {
    let certain =
        WATCH.with_borrow_mut(|watch| watch.as_mut().is_some_and(|watch| watch.answer(answer)));
    if !certain {
        schedule(false);
        return;
    }
    stop();
    // An effect of one signal can end the scope of another one.
    let ids: Vec<u64> = SIGNALS.with_borrow(|signals| signals.iter().map(|(id, _)| *id).collect());
    ids.into_iter().for_each(tell);
}

/// The version that the server says, or `None`.
async fn fetch() -> Option<String> {
    let window = web_sys::window()?;
    // Not `AbortSignal.timeout`: Chrome has it from 103 (complete from 124),
    // and a call of a function that is not there would leave the Rust code
    // half way.
    let limit = AbortController::new().ok()?;
    let controller = limit.clone();
    // Not `once_into_js`, which is freed only when it runs: this one is freed
    // here, after the timer is cleared.
    let abort = Closure::once(move || controller.abort());
    let timer = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            abort.as_ref().unchecked_ref(),
            TIMEOUT,
        )
        .ok()?;
    let version = ask(&window, &limit).await;
    window.clear_timeout_with_handle(timer);
    drop(abort);
    version
}

async fn ask(window: &Window, limit: &AbortController) -> Option<String> {
    let init = RequestInit::new();
    init.set_cache(RequestCache::NoStore);
    // A login page is not an answer.
    init.set_redirect(RequestRedirect::Error);
    init.set_signal(Some(&limit.signal()));
    let url = base_path::in_browser(PATH);
    let promise = window.fetch_with_str_and_init(&url, &init);
    let response: Response = JsFuture::from(promise).await.ok()?.dyn_into().ok()?;
    let content_type = response.headers().get("content-type").ok().flatten();
    let body = JsFuture::from(response.text().ok()?)
        .await
        .ok()?
        .as_string()?;
    let version = read_answer(
        response.status(),
        content_type.as_deref(),
        response.redirected(),
        &body,
    );
    version.map(str::to_owned)
}
