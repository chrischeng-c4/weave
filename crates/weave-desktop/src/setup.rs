//! What an app registers one time, before its first view.

use std::sync::Arc;

use surface::CellGridFit;
use surface_app::{
    AnimationFrame, AnimationUpdate, Appearance, CloseDecision, DisplayContrast, NodeGeometry,
    Queue, Shortcut,
};

use crate::app::Action;
use crate::latest::{self, LatestSender};
use crate::notifier::{self, Notifier};
use crate::sender::{self, Inbox, Pump, Sender, Wake};

/// The hook of [`Setup::cell_grid_fit_changed`].
type CellGridHook = Box<dyn FnMut(&str, CellGridFit) -> bool>;
/// The hook of [`Setup::animation_frame`].
type AnimationHook = Box<dyn FnMut(AnimationFrame<'_>) -> AnimationUpdate>;
/// The callback of [`Setup::node_geometry_changed`].
type NodeGeometryCallback = Box<dyn FnMut(&str, NodeGeometry) -> bool>;

/// The watched IDs, last-reported geometry, and callback of
/// [`Setup::node_geometry_changed`].
pub(crate) struct NodeGeometryHook {
    pub(crate) watched: Vec<(String, Option<NodeGeometry>)>,
    pub(crate) changed: NodeGeometryCallback,
}

/// What the setup function of [`crate::WeaveApp::new`] can ask for.
///
/// Each function that is registered here runs on the UI thread and belongs to
/// the app: it is dropped with the app and never runs after that. A second
/// registration of the same hook replaces the first one.
pub struct Setup {
    pub(crate) wake: Wake,
    pub(crate) pumps: Vec<Pump>,
    pub(crate) hooks: Hooks,
}

/// The optional functions of an app.
#[derive(Default)]
pub(crate) struct Hooks {
    pub(crate) title: Option<String>,
    pub(crate) title_from: Option<Box<dyn Fn() -> String>>,
    pub(crate) attach_queue: Option<Box<dyn FnOnce(Queue<Action>)>>,
    pub(crate) after_change: Option<Box<dyn FnMut()>>,
    pub(crate) viewport_changed: Option<Box<dyn FnMut(f32, f32) -> bool>>,
    pub(crate) cell_grid_fit_changed: Option<CellGridHook>,
    pub(crate) node_geometry_changed: Option<NodeGeometryHook>,
    pub(crate) close_requested: Option<Box<dyn FnMut() -> CloseDecision>>,
    pub(crate) shortcuts: Option<Box<dyn Fn() -> Vec<Shortcut<Action>>>>,
    pub(crate) appearance_changed: Option<Box<dyn FnMut(Appearance) -> bool>>,
    pub(crate) display_contrast_changed: Option<Box<dyn FnMut(DisplayContrast) -> bool>>,
    pub(crate) text_scale_from: Option<Box<dyn Fn() -> f32>>,
    pub(crate) cancel_transient: Option<Box<dyn FnMut() -> bool>>,
    pub(crate) animation_frame: Option<AnimationHook>,
    pub(crate) wake_on_redraw: bool,
}

impl Setup {
    pub(crate) fn new(wake: Wake) -> Self {
        Self {
            wake,
            pumps: Vec::new(),
            hooks: Hooks::default(),
        }
    }

    /// Sets a fixed window title. The default is "Weave".
    ///
    /// It replaces an earlier [`Setup::title_from`].
    pub fn title(&mut self, title: impl Into<String>) {
        self.hooks.title = Some(title.into());
        self.hooks.title_from = None;
    }

    /// Takes the title from the state, for example from a signal.
    ///
    /// `title` runs after `setup`, before the first view, and after each call of
    /// Surface that can change the state: an action, a `wake`, a viewport
    /// change, a change of a cell grid's fit, a change of a watched node's
    /// geometry, an animation frame that asks for a rebuild, an appearance or contrast change, a transient cancel, and a
    /// close request. It must only read. It replaces an earlier
    /// [`Setup::title`].
    ///
    /// The native host of Surface reads the title when it creates the window,
    /// and again after a wake, input and each frame that it draws. It sets the
    /// window title when it changed.
    pub fn title_from(&mut self, title: impl Fn() -> String + 'static) {
        self.hooks.title_from = Some(Box::new(title));
    }

    /// Gets the message queue of the runtime, one time, before the first view.
    ///
    /// Surface calls it in `Runtime::new`, after `setup`. Keep a clone to post
    /// an [`Action`] from code on the UI thread that is not an action, or to
    /// ask for a scroll. The queue is not `Send`.
    ///
    /// A message that is posted from outside a call of Surface waits for the
    /// next one, so call the wake function of the host after the post. A post
    /// after the app ended never runs.
    pub fn attach_queue(&mut self, attach: impl FnOnce(Queue<Action>) + 'static) {
        self.hooks.attach_queue = Some(Box::new(attach));
    }

    /// Runs `after` after each action and after each `wake`.
    ///
    /// It runs before Surface builds the next view, so the view shows what
    /// `after` writes. After a `wake` it runs when each receiver of
    /// [`Setup::receive`] is done. Surface can run several actions and then
    /// build one view: `after` runs once after each action, all before that
    /// build. It does not run for a viewport change, a close request or an
    /// animation frame.
    ///
    /// An action that `after` posts to the queue runs before the same build,
    /// and `after` runs after it too. So a post on each run never ends.
    pub fn after_change(&mut self, after: impl FnMut() + 'static) {
        self.hooks.after_change = Some(Box::new(after));
    }

    /// Gets the logical size of the window, before the layout, each time it
    /// changes. Return true when the view must be built again.
    ///
    /// Store the size: Surface does not call this again for the same size, also
    /// when the new view is refused.
    pub fn viewport_changed(&mut self, changed: impl FnMut(f32, f32) -> bool + 'static) {
        self.hooks.viewport_changed = Some(Box::new(changed));
    }

    /// Gets the columns and rows that fit a character-grid node, after the
    /// layout. Return true when the view must be built again.
    ///
    /// Surface calls it for each node that has a [`surface::CellGrid`], a stable
    /// ID and a nonzero size. It runs on the UI thread, inside the layout of a
    /// frame, after the layout and before the paint. The first call for a node
    /// comes after the first layout of its view, because the first view cannot
    /// know the size. Surface calls it again only when the fit or the cell size
    /// changes, and when a grid comes back after it left the view or had no
    /// size.
    ///
    /// Return true to build the view again. Surface then builds it before the
    /// next frame. Like [`Setup::viewport_changed`], the hook does not run
    /// [`Setup::after_change`].
    ///
    /// Surface stores the fit before it builds the view. So when the new view is
    /// refused, Surface does not call the hook again for the same fit. The hook
    /// must store what it needs, as the hook of [`Setup::viewport_changed`] does.
    ///
    /// A terminal uses this to resize its screen to the window. Without this
    /// call, the app never gets the fit.
    pub fn cell_grid_fit_changed(
        &mut self,
        changed: impl FnMut(&str, CellGridFit) -> bool + 'static,
    ) {
        self.hooks.cell_grid_fit_changed = Some(Box::new(changed));
    }

    /// Gets the laid-out [`surface_app::NodeGeometry`] of each named node when
    /// it changes after layout, scroll control, and text editing geometry
    /// settle. Return true when the view must be built again.
    ///
    /// Runs on the UI thread inside the layout pass of a frame, before paint,
    /// backed by `surface_app::Application::layout_changed`. The first call for
    /// a node comes after the first layout that contains it. Later calls come
    /// only when its geometry changes (bounds, clip, viewport, scroll offset,
    /// scrollable content size, or editor caret), or when a node comes back
    /// after leaving the view.
    ///
    /// A watched ID that is absent from the view causes no call and no error.
    /// Duplicate IDs in `ids` are ignored while preserving order. The bridge
    /// stores the latest reported geometry before calling `changed`, so a
    /// rebuild that produces the same geometry does not call the hook again or
    /// schedule endless frames. Like [`Setup::cell_grid_fit_changed`], this
    /// hook does not run [`Setup::after_change`].
    ///
    /// Without this registration, the bridge does no layout lookups and
    /// requests no extra frames.
    pub fn node_geometry_changed(
        &mut self,
        ids: impl IntoIterator<Item = impl Into<String>>,
        changed: impl FnMut(&str, NodeGeometry) -> bool + 'static,
    ) {
        let mut watched: Vec<(String, Option<NodeGeometry>)> = Vec::new();
        for id in ids {
            let id = id.into();
            if !watched.iter().any(|(existing, _)| existing == &id) {
                watched.push((id, None));
            }
        }
        self.hooks.node_geometry_changed = Some(NodeGeometryHook {
            watched,
            changed: Box::new(changed),
        });
    }

    /// Answers a request of the user to close the window. Without it, the app
    /// allows the close.
    ///
    /// To close the window later, call `close` on the queue of
    /// [`Setup::attach_queue`].
    pub fn close_requested(&mut self, decide: impl FnMut() -> CloseDecision + 'static) {
        self.hooks.close_requested = Some(Box::new(decide));
    }

    /// Receives the window's light or dark appearance. Return true when the
    /// view must be built again.
    pub fn on_appearance_changed(&mut self, changed: impl FnMut(Appearance) -> bool + 'static) {
        self.hooks.appearance_changed = Some(Box::new(changed));
    }

    /// Receives a host display-contrast preference. Return true when the view
    /// must be built again.
    pub fn on_display_contrast_changed(
        &mut self,
        changed: impl FnMut(DisplayContrast) -> bool + 'static,
    ) {
        self.hooks.display_contrast_changed = Some(Box::new(changed));
    }

    /// Supplies the text scale applied during layout, for example from a
    /// signal. Without it, the text scale is `1.0`.
    pub fn text_scale_from(&mut self, scale: impl Fn() -> f32 + 'static) {
        self.hooks.text_scale_from = Some(Box::new(scale));
    }

    /// Handles Escape for transient application UI outside modal scopes.
    /// Return true when the view must be built again.
    pub fn on_cancel_transient(&mut self, cancel: impl FnMut() -> bool + 'static) {
        self.hooks.cancel_transient = Some(Box::new(cancel));
    }

    /// Holds each `wake` until the next redraw, so a frequent wake does not
    /// run and rebuild the view more often than the window redraws.
    ///
    /// Use it when the state changes many times a second, for example from a
    /// stream of text or a terminal screen. The wakes that arrive before a
    /// redraw run once, just before its layout. Input that comes before that
    /// redraw meets the state from before the wake. A redraw can run without a
    /// drawn frame, for example while the GPU is late, so that state can be
    /// newer than the picture on screen. While the host puts a redraw off,
    /// input lays out the current state first, without the held wake. Without
    /// this call, each wake runs at once.
    ///
    /// While the window cannot draw, for example when it is hidden or
    /// minimized, the host runs these held wakes at most about 60 times a
    /// second. The first wake after a quiet time runs at once, later wakes
    /// share the next run, and the last wake always runs. A direct call of
    /// `Runtime::wake` is not held: it runs at once. Use it only for wakes that
    /// come from the threads of the app. The default is false.
    pub fn wake_on_redraw(&mut self) {
        self.hooks.wake_on_redraw = true;
    }

    /// Gives the global keyboard shortcuts of the current state.
    ///
    /// Surface reads the table for each key, and it can read it more than one
    /// time for one key. So `table` must have no side effects, and it must not
    /// make signals.
    pub fn shortcuts(&mut self, table: impl Fn() -> Vec<Shortcut<Action>> + 'static) {
        self.hooks.shortcuts = Some(Box::new(table));
    }

    /// Runs at the start of each frame that Surface draws, before the view
    /// build and the layout, backed by
    /// `surface_app::Application::animation_frame`.
    ///
    /// The [`AnimationFrame`] has the frame time, the reduced-motion
    /// preference, the DOM and the layout of the frame before. The first frame
    /// has no layout. Return `rebuild` to build the view again, and
    /// `request_next` to get one more frame. Surface also calls the hook for
    /// frames that the hook did not ask for, and when it lays out the state but
    /// draws nothing, so do not count calls as frames or as time.
    ///
    /// It runs inside a reactive batch. A signal write is shown only when the
    /// hook returns `rebuild`, which also refreshes [`Setup::title_from`]. It
    /// does not run [`Setup::after_change`]. Without this call, the bridge asks
    /// for no frames.
    pub fn animation_frame(
        &mut self,
        frame: impl FnMut(AnimationFrame<'_>) -> AnimationUpdate + 'static,
    ) {
        self.hooks.animation_frame = Some(Box::new(frame));
    }

    /// Makes the way from another thread to the signals.
    ///
    /// Give a clone of the [`Sender`] to a thread. `receive` runs on the UI
    /// thread for each value, in the order of one sender, and it may write
    /// signals. It is dropped when the app ends.
    ///
    /// This is [`Setup::channel`] and [`Setup::receive`] in one step.
    pub fn sender<T: Send + 'static>(&mut self, receive: impl FnMut(T) + 'static) -> Sender<T> {
        let (sender, inbox) = self.channel();
        self.receive(inbox, receive);
        sender
    }

    /// Makes a single-slot conflating channel from any thread to the UI thread.
    ///
    /// Calling [`LatestSender::send`] overwrites any unread value and wakes the
    /// UI once. `handler` runs on the UI thread with the most recently sent
    /// value.
    ///
    /// This is [`Setup::latest_channel`] and [`Setup::receive`] in one step.
    pub fn latest<T: Send + 'static>(
        &mut self,
        handler: impl FnMut(T) + 'static,
    ) -> LatestSender<T> {
        let (sender, inbox) = self.latest_channel();
        self.receive(inbox, handler);
        sender
    }

    /// Makes a way to say "something changed" from any thread.
    ///
    /// `receive` runs on the UI thread, one time for all the notices that came
    /// before a `wake`. A notice that comes while `receive` runs is not lost: it
    /// runs `receive` again at the next `wake`.
    ///
    /// This is [`Setup::merged_channel`] and [`Setup::receive`] in one step.
    pub fn notifier(&mut self, mut receive: impl FnMut() + 'static) -> Notifier {
        let (notifier, inbox) = self.merged_channel();
        self.receive(inbox, move |()| receive());
        notifier
    }

    /// Makes a [`Sender`] whose receiver comes later.
    ///
    /// Use it when the receiver needs a value that needs the sender: make the
    /// channel, make the value, then call [`Setup::receive`]. Values that are
    /// sent in between wait. A dropped [`Inbox`] closes the channel.
    pub fn channel<T: Send + 'static>(&mut self) -> (Sender<T>, Inbox<T>) {
        sender::channel(Arc::clone(&self.wake))
    }

    /// Makes a [`LatestSender`] whose receiver comes later, as
    /// [`Setup::channel`] does for a [`Sender`].
    pub fn latest_channel<T: Send + 'static>(&mut self) -> (LatestSender<T>, Inbox<T>) {
        latest::channel(Arc::clone(&self.wake))
    }

    /// Makes a [`Notifier`] whose receiver comes later, as [`Setup::channel`]
    /// does for a [`Sender`].
    pub fn merged_channel(&mut self) -> (Notifier, Inbox<()>) {
        notifier::channel(Arc::clone(&self.wake))
    }

    /// Gives the receiver of a [`Setup::channel`], [`Setup::latest_channel`] or
    /// a [`Setup::merged_channel`].
    ///
    /// Receivers run at each `wake` in the order of these calls.
    pub fn receive<T>(&mut self, inbox: Inbox<T>, receive: impl FnMut(T) + 'static) {
        self.pumps.push(inbox.connect(Box::new(receive)));
    }
}
