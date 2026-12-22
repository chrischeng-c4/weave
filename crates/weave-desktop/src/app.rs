//! The `surface_app::Application` that runs a weave view function.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::sync::Arc;

use surface::CellGridFit;
use surface_app::{
    AnimationFrame, AnimationUpdate, Appearance, Application, CloseDecision, DisplayContrast,
    LayoutReport, Queue, Shortcut, View, ViewLifetime,
};
use weave_async::testing::ClockHandle;
use weave_reactive::{Scope, scope};

use crate::driver::AppDriver;
use crate::sender::Pump;
use crate::setup::{Hooks, Setup};

/// What a control does when the user acts on it. Make one with [`action`].
pub type Action = Rc<dyn Fn()>;

/// Makes the [`Action`] of a control. It runs on the UI thread.
pub fn action(f: impl Fn() + 'static) -> Action {
    Rc::new(f)
}

/// Keep each scope available for as long as Surface retains its bindings.
struct ViewScope {
    scope: Scope,
    lifetime: ViewLifetime,
}

/// A Surface application whose state is weave signals.
///
/// Surface builds the view once for each flush: it runs the queued actions, then
/// builds. Signal writes inside each action are batched so effects and memos
/// run once per action. So are those of all the receivers of a `wake`. Each
/// timer and each answer has a batch of its own. It can build more often:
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
/// The timers, loads and writes of `weave-async` run in the app: a `wake` runs
/// what is due. The end of the app drops them, also a write that still runs.
/// Make a `load` in the setup function: in the view function it starts again
/// at each rebuild.
///
/// A signal made inside an [`Action`], a receiver or a hook of [`Setup`] has no
/// owner and lives as long as the thread. Do not make signals there.
pub struct WeaveApp {
    /// The current title, because `Application::title` returns a reference.
    title: String,
    view: Box<dyn Fn() -> View<Action>>,
    driver: AppDriver,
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
    /// The test clock that the app was made under.
    pub(crate) fn clock(&self) -> Option<&ClockHandle> {
        self.driver.clock()
    }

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
        let driver = AppDriver::new(&cx.wake);
        let ((state, view), root) = driver.enter(|| scope(|| setup(&mut cx)));
        let title = cx.hooks.title.take();
        let mut app = Self {
            title: title.unwrap_or_else(|| "Weave".to_owned()),
            view: Box::new(view),
            driver,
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
            self.title = self.driver.enter(title);
        }
    }

    /// What follows an action and a wake, before Surface builds the view.
    fn changed(&mut self) {
        if let Some(after) = &mut self.hooks.after_change {
            self.driver.batch(after);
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
        let ended = catch_unwind(AssertUnwindSafe(|| self.driver.batch(|| action())));
        self.changed();
        if let Err(panic) = ended {
            resume_unwind(panic);
        }
    }

    fn attach_queue(&mut self, queue: Queue<Action>) {
        if let Some(attach) = self.hooks.attach_queue.take() {
            self.driver.batch(|| attach(queue));
        }
        // The caller can write the state between `new` and `Runtime::new`.
        self.refresh_title();
    }

    fn wake(&mut self) {
        // A panic waits: the wake of the other receivers and of the driver is
        // used up, and the title and the hook follow what was delivered.
        let mut parts = Vec::with_capacity(self.pumps.len() + 2);
        // The readers run at the end of the batch.
        let read = catch_unwind(AssertUnwindSafe(|| {
            self.driver.batch(|| {
                for pump in &mut self.pumps {
                    parts.push(catch_unwind(AssertUnwindSafe(pump)));
                }
            });
            false
        }));
        parts.push(read);
        // Not in that batch: an effect runs before the next timer, as on each
        // host.
        parts.push(catch_unwind(AssertUnwindSafe(|| self.driver.run())));
        let changed = parts.iter().any(|part| *part.as_ref().unwrap_or(&true));
        if changed || self.hooks.after_change.is_some() {
            self.changed();
        }
        if let Some(panic) = parts.into_iter().find_map(Result::err) {
            resume_unwind(panic);
        }
    }

    fn viewport_changed(&mut self, width: f32, height: f32) -> bool {
        let Some(changed) = &mut self.hooks.viewport_changed else {
            return false;
        };
        let rebuild = self.driver.batch(|| changed(width, height));
        self.refresh_title();
        rebuild
    }

    fn cell_grid_fit_changed(&mut self, id: &str, fit: CellGridFit) -> bool {
        let Some(changed) = &mut self.hooks.cell_grid_fit_changed else {
            return false;
        };
        let rebuild = self.driver.batch(|| changed(id, fit));
        self.refresh_title();
        rebuild
    }

    fn layout_changed(&mut self, layout: LayoutReport<'_>) -> bool {
        let Some(hook) = &mut self.hooks.node_geometry_changed else {
            return false;
        };
        let mut called = false;
        let mut rebuild = false;
        self.driver.batch(|| {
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
        let update = self.driver.batch(|| hook(frame));
        if update.rebuild {
            self.refresh_title();
        }
        update
    }

    fn close_requested(&mut self) -> CloseDecision {
        let Some(decide) = &mut self.hooks.close_requested else {
            return CloseDecision::Allow;
        };
        let decision = self.driver.batch(decide);
        self.refresh_title();
        decision
    }

    fn appearance_changed(&mut self, appearance: Appearance) -> bool {
        let Some(changed) = &mut self.hooks.appearance_changed else {
            return false;
        };
        let rebuild = self.driver.batch(|| changed(appearance));
        self.refresh_title();
        rebuild
    }

    fn display_contrast_changed(&mut self, contrast: DisplayContrast) -> bool {
        let Some(changed) = &mut self.hooks.display_contrast_changed else {
            return false;
        };
        let rebuild = self.driver.batch(|| changed(contrast));
        self.refresh_title();
        rebuild
    }

    fn text_scale(&self) -> f32 {
        self.hooks
            .text_scale_from
            .as_ref()
            .map_or(1.0, |scale| self.driver.enter(scale))
    }

    fn cancel_transient(&mut self) -> bool {
        let Some(cancel) = &mut self.hooks.cancel_transient else {
            return false;
        };
        let rebuild = self.driver.batch(cancel);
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
            .map_or_else(Vec::new, |table| self.driver.enter(table))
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
                if !views[index].lifetime.is_alive() {
                    dead.push(views.remove(index).scope);
                } else {
                    index += 1;
                }
            }
            dead
        };
        self.driver.enter(|| {
            for scope in dead {
                scope.dispose();
            }
        });
        let (mut view, owner) = self.driver.enter(|| scope(|| (self.view)()));
        self.views.borrow_mut().push(ViewScope {
            scope: owner,
            lifetime: view.lifetime(),
        });
        view
    }
}

impl Drop for WeaveApp {
    fn drop(&mut self) {
        // The receivers go first, so a late `send` or `notify` returns false.
        // The hooks go next, while the signals are still there. The view
        // scopes go before the root, because they may use its signals.
        // What code of the app adds here goes with the driver, which is dropped
        // last: it drops what has no scope, and the writes that still run.
        self.driver.enter(|| {
            self.pumps.clear();
            self.hooks = Hooks::default();
            while let Some(view) = self.views.get_mut().pop() {
                view.scope.dispose();
            }
            if let Some(root) = self.root.take() {
                root.dispose();
            }
        });
    }
}
