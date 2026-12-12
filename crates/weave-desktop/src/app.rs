//! The `surface_app::Application` that runs a weave view function.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use surface_app::{Application, View};
use weave_reactive::{Scope, scope};

use crate::sender::{self, Sender, Wake};

/// What a control does when the user acts on it. Make one with [`action`].
pub type Action = Rc<dyn Fn()>;

/// Makes the [`Action`] of a control. It runs on the UI thread.
pub fn action(f: impl Fn() + 'static) -> Action {
    Rc::new(f)
}

/// What the setup function of [`WeaveApp::new`] can ask for.
pub struct Setup {
    title: String,
    wake: Wake,
    inboxes: Vec<Box<dyn FnMut()>>,
}

impl Setup {
    /// Sets the window title. The default is "Weave".
    pub fn title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// Makes the way from another thread to the signals.
    ///
    /// Give a clone of the [`Sender`] to a thread. `receive` runs on the UI
    /// thread for each value, in the order of one sender, and it may write
    /// signals. It is dropped when the app ends.
    pub fn sender<T: Send + 'static>(&mut self, receive: impl FnMut(T) + 'static) -> Sender<T> {
        let (sender, inbox) = sender::channel(Arc::clone(&self.wake), receive);
        self.inboxes.push(inbox);
        sender
    }
}

/// A Surface application whose state is weave signals.
///
/// Surface builds the view once for each flush: it runs the queued actions, then
/// builds. So the writes of one action give one view. It can build more often:
/// one input event can send several actions, a build can send a cancel action,
/// and a wake builds even when nothing was sent. The view function must have no
/// side effects and must not depend on how often it runs.
///
/// The app owns the signals, effects and cleanups of the setup function. It
/// disposes them when it is dropped. What one run of the view function makes
/// lives until two later runs, so prefer to make signals in the setup function:
/// a signal made in the view function starts again at each rebuild.
///
/// A signal made inside an [`Action`] or a [`Setup::sender`] function has no
/// owner and lives as long as the thread. Do not make signals there.
pub struct WeaveApp {
    title: String,
    view: Box<dyn Fn() -> View<Action>>,
    inboxes: Vec<Box<dyn FnMut()>>,
    root: Option<Scope>,
    /// The scopes of the last two runs of the view function, the newest last.
    /// Surface keeps the old view, and its actions, when it rejects a new one.
    /// `cancel_pointer` can also take an action of the current view, build again,
    /// and only then run it. So one scope is not enough.
    views: RefCell<VecDeque<Scope>>,
}

impl WeaveApp {
    /// Runs `setup` once and keeps the view function that it returns.
    ///
    /// `wake` must ask the event loop to call `Application::wake`. With the
    /// native host that is `move || handle.wake()` of its `WakeHandle`.
    pub fn new<V>(
        wake: impl Fn() + Send + Sync + 'static,
        setup: impl FnOnce(&mut Setup) -> V,
    ) -> Self
    where
        V: Fn() -> View<Action> + 'static,
    {
        let mut cx = Setup {
            title: "Weave".to_owned(),
            wake: Arc::new(wake),
            inboxes: Vec::new(),
        };
        let (view, root) = scope(|| setup(&mut cx));
        Self {
            title: cx.title,
            view: Box::new(view),
            inboxes: cx.inboxes,
            root: Some(root),
            views: RefCell::default(),
        }
    }
}

impl Application for WeaveApp {
    type Message = Action;

    fn title(&self) -> &str {
        &self.title
    }

    fn update(&mut self, action: Action) {
        action();
    }

    fn wake(&mut self) {
        for inbox in &mut self.inboxes {
            inbox();
        }
    }

    fn view(&self) -> View<Action> {
        // A cleanup is user code: dispose outside the borrow.
        let oldest = {
            let mut views = self.views.borrow_mut();
            (views.len() > 1).then(|| views.pop_front()).flatten()
        };
        if let Some(oldest) = oldest {
            oldest.dispose();
        }
        let (view, owner) = scope(|| (self.view)());
        self.views.borrow_mut().push_back(owner);
        view
    }
}

impl Drop for WeaveApp {
    fn drop(&mut self) {
        // The inboxes go first, so a late `send` returns false. The view
        // scopes go before the root, because they may use its signals.
        self.inboxes.clear();
        while let Some(owner) = self.views.get_mut().pop_back() {
            owner.dispose();
        }
        if let Some(root) = self.root.take() {
            root.dispose();
        }
    }
}
