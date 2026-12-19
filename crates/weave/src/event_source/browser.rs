//! The connection of an `EventSource` in the browser.
//!
//! The listeners of a connection hold the [`Link`], and the link holds the
//! connection. So a source stays until something ends the connection: `close`,
//! a refusal of the server, or the cleanup of the scope.
//!
//! A handler is user code and can do all of that while it runs. So no borrow
//! of the link lasts over a call of a handler or a write of a signal, and the
//! closures of a connection are freed in a later task.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use weave_reactive::{ReadSignal, WriteSignal};
use web_sys::MessageEvent;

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
        // One of these closures can be the one that is running.
        let listeners = std::mem::take(&mut self.listeners);
        let Some(window) = web_sys::window() else {
            listeners.into_iter().for_each(Closure::forget);
            return;
        };
        let later = Closure::once_into_js(move || drop(listeners));
        let _ = window.set_timeout_with_callback(later.unchecked_ref());
    }
}

/// What all copies of one `EventSource` share.
pub(super) struct Link {
    url: String,
    state: ReadSignal<SourceState>,
    set_state: WriteSignal<SourceState>,
    handlers: RefCell<Vec<(String, Handler)>>,
    connection: RefCell<Option<Connection>>,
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
            generation: Cell::new(0),
            disposed: Cell::new(false),
        });
        if !link.connect() {
            link.show(SourceState::Closed);
        }
        link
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
        true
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
            self.disconnect();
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
        self.disconnect();
        self.show(SourceState::Closed);
    }

    pub(super) fn reopen(self: &Rc<Self>) {
        if self.disposed.get() {
            return;
        }
        self.disconnect();
        let state = if self.connect() {
            SourceState::Connecting
        } else {
            SourceState::Closed
        };
        self.show(state);
    }

    /// The end of the scope. The handlers go too: they can hold a copy of the
    /// source.
    pub(super) fn dispose(&self) {
        self.disposed.set(true);
        self.disconnect();
        let handlers = std::mem::take(&mut *self.handlers.borrow_mut());
        drop(handlers);
    }
}
