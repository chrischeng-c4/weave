//! The `surface_app::Application` that runs a weave view function.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use surface::CellGridFit;
use surface_app::{
    AnimationFrame, AnimationUpdate, Appearance, Application, CloseDecision, DisplayContrast,
    LayoutReport, Queue, Shortcut, View,
};
use weave_reactive::{Scope, batch, scope};

use crate::sender::Pump;
use crate::setup::{Hooks, Setup};

/// What a control does when the user acts on it. Make one with [`action`].
pub type Action = Rc<dyn Fn()>;

/// Makes the [`Action`] of a control. It runs on the UI thread.
pub fn action(f: impl Fn() + 'static) -> Action {
    Rc::new(f)
}

/// A scope created during one call to `Application::view`, paired with a weak
/// witness whose strong handle lives inside the returned `View`.
///
/// While `surface-app` holds the installed `View`, `live.strong_count() > 0`.
/// When `surface-app` refuses a candidate view or replaces an older view, its
/// witness drops immediately (`live.strong_count() == 0`).
struct ViewScope {
    scope: Scope,
    live: Weak<()>,
}

/// A Surface application whose state is weave signals.
///
/// Surface builds the view once for each flush: it runs the queued actions, then
/// builds. Signal writes inside each action and each `wake` are batched so
/// effects and memos run once per action or wake. It can build more often:
/// one input event can send several actions, a build can send a cancel action,
/// and a wake builds even when nothing was sent. The view function must have no
/// side effects and must not depend on how often it runs.
///
/// The app owns the signals, effects and cleanups of the setup function. It
/// disposes them when it is dropped. Each run of the view function gets its own
/// scope; the active installed view's scope stays alive even across consecutive
/// refused views, while replaced or refused candidate scopes are disposed on
/// the next build. Prefer to make signals in the setup function: a signal made
/// in the view function starts again at each rebuild.
///
/// A signal made inside an [`Action`], a receiver or a hook of [`Setup`] has no
/// owner and lives as long as the thread. Do not make signals there.
pub struct WeaveApp {
    /// The current title, because `Application::title` returns a reference.
    title: String,
    view: Box<dyn Fn() -> View<Action>>,
    pumps: Vec<Pump>,
    hooks: Hooks,
    root: Option<Scope>,
    /// Live view scopes: the currently installed view stays alive regardless of
    /// how many consecutive candidate views `surface-app` refuses, and the
    /// just-replaced view stays alive through one more build so `cancel_pointer`
    /// can still run an action taken from it before rebuilding.
    views: RefCell<Vec<ViewScope>>,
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
        Self::with_state(wake, |cx| ((), setup(cx))).0
    }

    /// Like [`WeaveApp::new`], and `setup` also returns a value for the caller.
    ///
    /// Use it to get handles to the state out of `setup`, for example for code
    /// that runs before the host starts. The value is not part of the app, and
    /// it does not keep the signals alive: do not use a signal of it after the
    /// app is dropped.
    pub fn with_state<S, V>(
        wake: impl Fn() + Send + Sync + 'static,
        setup: impl FnOnce(&mut Setup) -> (S, V),
    ) -> (Self, S)
    where
        V: Fn() -> View<Action> + 'static,
    {
        let mut cx = Setup::new(Arc::new(wake));
        let ((state, view), root) = scope(|| setup(&mut cx));
        let title = cx.hooks.title.take();
        let mut app = Self {
            title: title.unwrap_or_else(|| "Weave".to_owned()),
            view: Box::new(view),
            pumps: cx.pumps,
            hooks: cx.hooks,
            root: Some(root),
            views: RefCell::default(),
        };
        app.refresh_title();
        (app, state)
    }

    fn refresh_title(&mut self) {
        if let Some(title) = &self.hooks.title_from {
            self.title = title();
        }
    }

    /// What follows an action and a wake, before Surface builds the view.
    fn changed(&mut self) {
        if let Some(after) = &mut self.hooks.after_change {
            batch(after);
        }
        self.refresh_title();
    }
}

impl Application for WeaveApp {
    type Message = Action;

    fn title(&self) -> &str {
        &self.title
    }

    fn update(&mut self, action: Action) {
        batch(|| action());
        self.changed();
    }

    fn attach_queue(&mut self, queue: Queue<Action>) {
        if let Some(attach) = self.hooks.attach_queue.take() {
            batch(|| attach(queue));
        }
        // The caller can write the state between `new` and `Runtime::new`.
        self.refresh_title();
    }

    fn wake(&mut self) {
        let mut delivered = false;
        batch(|| {
            for pump in &mut self.pumps {
                if pump() {
                    delivered = true;
                }
            }
        });
        if delivered || self.hooks.after_change.is_some() {
            self.changed();
        }
    }

    fn viewport_changed(&mut self, width: f32, height: f32) -> bool {
        let Some(changed) = &mut self.hooks.viewport_changed else {
            return false;
        };
        let rebuild = batch(|| changed(width, height));
        self.refresh_title();
        rebuild
    }

    fn cell_grid_fit_changed(&mut self, id: &str, fit: CellGridFit) -> bool {
        let Some(changed) = &mut self.hooks.cell_grid_fit_changed else {
            return false;
        };
        let rebuild = batch(|| changed(id, fit));
        self.refresh_title();
        rebuild
    }

    fn layout_changed(&mut self, layout: LayoutReport<'_>) -> bool {
        let Some(hook) = &mut self.hooks.node_geometry_changed else {
            return false;
        };
        let mut called = false;
        let mut rebuild = false;
        batch(|| {
            for (id, last) in &mut hook.watched {
                match layout.node(id) {
                    Some(geometry) => {
                        if *last != Some(geometry) {
                            *last = Some(geometry);
                            called = true;
                            if (hook.changed)(id, geometry) {
                                rebuild = true;
                            }
                        }
                    }
                    None => {
                        *last = None;
                    }
                }
            }
        });
        if called {
            self.refresh_title();
        }
        rebuild
    }

    fn animation_frame(&mut self, frame: AnimationFrame<'_>) -> AnimationUpdate {
        let Some(hook) = &mut self.hooks.animation_frame else {
            return AnimationUpdate::default();
        };
        let update = batch(|| hook(frame));
        if update.rebuild {
            self.refresh_title();
        }
        update
    }

    fn close_requested(&mut self) -> CloseDecision {
        let Some(decide) = &mut self.hooks.close_requested else {
            return CloseDecision::Allow;
        };
        let decision = batch(decide);
        self.refresh_title();
        decision
    }

    fn appearance_changed(&mut self, appearance: Appearance) -> bool {
        let Some(changed) = &mut self.hooks.appearance_changed else {
            return false;
        };
        let rebuild = batch(|| changed(appearance));
        self.refresh_title();
        rebuild
    }

    fn display_contrast_changed(&mut self, contrast: DisplayContrast) -> bool {
        let Some(changed) = &mut self.hooks.display_contrast_changed else {
            return false;
        };
        let rebuild = batch(|| changed(contrast));
        self.refresh_title();
        rebuild
    }

    fn text_scale(&self) -> f32 {
        self.hooks
            .text_scale_from
            .as_ref()
            .map_or(1.0, |scale| scale())
    }

    fn cancel_transient(&mut self) -> bool {
        let Some(cancel) = &mut self.hooks.cancel_transient else {
            return false;
        };
        let rebuild = batch(cancel);
        self.refresh_title();
        rebuild
    }

    fn wake_on_redraw(&self) -> bool {
        self.hooks.wake_on_redraw
    }

    fn shortcuts(&self) -> Vec<Shortcut<Action>> {
        self.hooks
            .shortcuts
            .as_ref()
            .map_or_else(Vec::new, |table| table())
    }

    fn view(&self) -> View<Action> {
        // Dispose any scope whose view is no longer held by `surface-app`
        // (refused candidates or previously replaced views). Cleanups are user
        // code, so collect them first and dispose outside the RefCell borrow.
        // The currently installed view still holds its token until `install_view`
        // replaces it after this call returns, so it stays alive even across
        // consecutive refused views and through `cancel_pointer`.
        let dead: Vec<Scope> = {
            let mut views = self.views.borrow_mut();
            let mut dead = Vec::new();
            let mut index = 0;
            while index < views.len() {
                if views[index].live.strong_count() == 0 {
                    dead.push(views.remove(index).scope);
                } else {
                    index += 1;
                }
            }
            dead
        };
        for scope in dead {
            scope.dispose();
        }
        let token = Rc::new(());
        let live = Rc::downgrade(&token);
        let (view, owner) = scope(|| (self.view)());
        // Attach the liveness witness to the root view. For a non-modal root
        // node, `surface-app` never invokes this callback during paint, yet
        // drops the closure as soon as the candidate view is refused or
        // replaced by a newer installed view.
        let view = view.paint_modal_panel_transform(move || {
            let _ = &token;
            None
        });
        self.views
            .borrow_mut()
            .push(ViewScope { scope: owner, live });
        view
    }
}

impl Drop for WeaveApp {
    fn drop(&mut self) {
        // The receivers go first, so a late `send` or `notify` returns false.
        // The hooks go next, while the signals are still there. The view
        // scopes go before the root, because they may use its signals.
        self.pumps.clear();
        self.hooks = Hooks::default();
        while let Some(view) = self.views.get_mut().pop() {
            view.scope.dispose();
        }
        if let Some(root) = self.root.take() {
            root.dispose();
        }
    }
}
