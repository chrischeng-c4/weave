//! The connection of an `EventSource` in the browser.
//!
//! The listeners of a connection hold the [`Link`], and the link holds the
//! connection. So a source stays until something ends the connection: `close`,
//! a refusal of the server, or the cleanup of the scope.
//!
//! A browser keeps a page that the reader leaves, to show it again, and an
//! `EventSource` of that page stays open. With HTTP/1.1 a few such pages use
//! all connections to the host. So a source closes when its page is hidden to
//! be kept, and connects again when the page is shown.
//!
//! A handler is user code and can do all of that while it runs. So no borrow
//! of the link lasts over a call of a handler or a write of a signal, and the
//! closures of a connection are freed in a later task.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use weave_reactive::{ReadSignal, WriteSignal};
use web_sys::{MessageEvent, PageTransitionEvent};

use super::{SourceEvent, SourceState};

type Handler = Rc<RefCell<dyn FnMut(SourceEvent)>>;
type Listener = Closure<dyn FnMut(web_sys::Event)>;

/// One `web_sys::EventSource` with its listeners.
struct Connection {
    source: web_sys::EventSource,
    listeners: Vec<Listener>,
}

impl Connection {
    fn listen(&mut self, name: &str, listener: impl FnMut(web_sys::Event) + 'static) {
        let listener = Listener::new(listener);
        let _ = self
            .source
            .add_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
        self.listeners.push(listener);
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.source.close();
        free_later(std::mem::take(&mut self.listeners));
    }
}

/// The listeners of `pagehide` and `pageshow` on the window. They are there as
/// long as the source wants a connection.
struct Page {
    window: web_sys::Window,
    listeners: Vec<(&'static str, Listener)>,
}

impl Drop for Page {
    fn drop(&mut self) {
        let listeners = std::mem::take(&mut self.listeners);
        for (name, listener) in &listeners {
            let _ = self
                .window
                .remove_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
        }
        free_later(
            listeners
                .into_iter()
                .map(|(_, listener)| listener)
                .collect(),
        );
    }
}

/// Frees closures in a later task: one of them can be the one that is running.
fn free_later(listeners: Vec<Listener>) {
    let Some(window) = web_sys::window() else {
        listeners.into_iter().for_each(Closure::forget);
        return;
    };
    let later = Closure::once_into_js(move || drop(listeners));
    let _ = window.set_timeout_with_callback(later.unchecked_ref());
}

/// What all copies of one `EventSource` share.
pub(super) struct Link {
    url: String,
    state: ReadSignal<SourceState>,
    set_state: WriteSignal<SourceState>,
    handlers: RefCell<Vec<(String, Handler)>>,
    connection: RefCell<Option<Connection>>,
    page: RefCell<Option<Page>>,
    /// Goes up when a connection ends. A listener of an older one does nothing.
    generation: Cell<u64>,
    /// The scope is gone, and with it the signal of the state.
    disposed: Cell<bool>,
}

impl Link {
    pub(super) fn new(
        url: String,
        state: ReadSignal<SourceState>,
        set_state: WriteSignal<SourceState>,
    ) -> Rc<Self> {
        let link = Rc::new(Self {
            url,
            state,
            set_state,
            handlers: RefCell::default(),
            connection: RefCell::default(),
            page: RefCell::default(),
            generation: Cell::new(0),
            disposed: Cell::new(false),
        });
        if !link.connect() {
            link.refused();
        }
        link
    }

    /// Shows `Closed` for a URL that the browser does not take, in a later
    /// task. The island can be hydrating now, and the server wrote
    /// `Connecting`. A cleanup before that task makes `show` do nothing.
    fn refused(self: &Rc<Self>) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let link = Rc::clone(self);
        let later = Closure::once_into_js(move || link.show(SourceState::Closed));
        let _ = window.set_timeout_with_callback(later.unchecked_ref());
    }

    /// Opens a connection. `false` when the browser does not take the URL.
    fn connect(self: &Rc<Self>) -> bool {
        let Ok(source) = web_sys::EventSource::new(&self.url) else {
            return false;
        };
        let mut connection = Connection {
            source,
            listeners: Vec::new(),
        };
        let generation = self.generation.get();
        for name in ["open", "error"] {
            let (link, source) = (Rc::clone(self), connection.source.clone());
            connection.listen(name, move |_| link.follow(generation, &source));
        }
        for (name, handler) in self.handlers.borrow().iter() {
            self.listen(&mut connection, name, Rc::clone(handler));
        }
        *self.connection.borrow_mut() = Some(connection);
        self.watch_page();
        true
    }

    fn watch_page(self: &Rc<Self>) {
        let Some(window) = web_sys::window() else {
            return;
        };
        if self.page.borrow().is_some() {
            return;
        }
        let listeners = ["pagehide", "pageshow"].map(|name| {
            let link = Rc::clone(self);
            let listener = Listener::new(move |event: web_sys::Event| {
                // Only a page that the browser keeps, or shows again.
                let kept = event
                    .dyn_ref::<PageTransitionEvent>()
                    .is_some_and(PageTransitionEvent::persisted);
                if kept && name == "pagehide" {
                    link.pause();
                } else if kept {
                    link.resume();
                }
            });
            let _ =
                window.add_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
            (name, listener)
        });
        *self.page.borrow_mut() = Some(Page {
            window,
            listeners: listeners.into(),
        });
    }

    /// The page is hidden. The source still wants a connection.
    fn pause(&self) {
        if !self.disposed.get() && self.connection.borrow().is_some() {
            self.disconnect();
            self.show(SourceState::Connecting);
        }
    }

    /// The page is shown again.
    fn resume(self: &Rc<Self>) {
        let wanted = self.page.borrow().is_some() && self.connection.borrow().is_none();
        if !self.disposed.get() && wanted && !self.connect() {
            self.stop();
            self.refused();
        }
    }

    fn listen(self: &Rc<Self>, connection: &mut Connection, name: &str, handler: Handler) {
        let (link, generation) = (Rc::clone(self), self.generation.get());
        connection.listen(name, move |event| {
            if link.is_old(generation) {
                return;
            }
            // `error` and `open` are also events of the connection itself.
            let Ok(message) = event.dyn_into::<MessageEvent>() else {
                return;
            };
            let event = SourceEvent {
                data: message.data().as_string().unwrap_or_default(),
                id: message.last_event_id(),
            };
            if let Ok(mut handler) = handler.try_borrow_mut() {
                handler(event);
            }
        });
    }

    fn is_old(&self, generation: u64) -> bool {
        self.disposed.get() || self.generation.get() != generation
    }

    /// Takes the state from the browser.
    fn follow(&self, generation: u64, source: &web_sys::EventSource) {
        if self.is_old(generation) {
            return;
        }
        let state = match source.ready_state() {
            web_sys::EventSource::CONNECTING => SourceState::Connecting,
            web_sys::EventSource::OPEN => SourceState::Open,
            _ => SourceState::Closed,
        };
        if state == SourceState::Closed {
            self.stop();
        }
        self.show(state);
    }

    /// Writes the state. An effect that reads it can end the source, so this
    /// is the last thing that a caller does.
    fn show(&self, state: SourceState) {
        if !self.disposed.get() && self.state.get_untracked() != state {
            self.set_state.set(state);
        }
    }

    fn disconnect(&self) {
        self.generation.set(self.generation.get() + 1);
        let old = self.connection.borrow_mut().take();
        drop(old);
    }

    /// Ends the connection, and wants no other one.
    fn stop(&self) {
        self.disconnect();
        let page = self.page.borrow_mut().take();
        drop(page);
    }

    pub(super) fn on(self: &Rc<Self>, name: &str, handler: Handler) {
        if self.disposed.get() {
            return;
        }
        self.handlers
            .borrow_mut()
            .push((name.to_owned(), Rc::clone(&handler)));
        if let Some(connection) = self.connection.borrow_mut().as_mut() {
            self.listen(connection, name, handler);
        }
    }

    pub(super) fn close(&self) {
        if self.disposed.get() {
            return;
        }
        self.stop();
        self.show(SourceState::Closed);
    }

    pub(super) fn reopen(self: &Rc<Self>) {
        if self.disposed.get() {
            return;
        }
        self.disconnect();
        if self.connect() {
            self.show(SourceState::Connecting);
        } else {
            self.stop();
            self.refused();
        }
    }

    /// The end of the scope. The handlers go too: they can hold a copy of the
    /// source.
    pub(super) fn dispose(&self) {
        self.disposed.set(true);
        self.stop();
        let handlers = std::mem::take(&mut *self.handlers.borrow_mut());
        drop(handlers);
    }
}
