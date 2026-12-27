# ADR 0008: a desktop bridge from Weave state to Surface views

Status: accepted as a prototype (2026-12-12). The hooks, the merged notices and the state from `setup` were added on the same day, for the first consumer. The animation frame hook was added on 2026-12-18.

## Context

Weave is the framework. [Surface](https://github.com/chrischeng-c4/surface) is a component library with its own app loop (`surface-app`) and native host (`surface-platform`).
Weave may depend on Surface. Surface never depends on Weave.

The question for this prototype: can a native macOS app keep its state in Weave signals and draw its UI with Surface?
The later `weave-surface` crate, for a canvas island in a web page, is a different thing.

## Decisions

### The boundary

1. The crate `weave-desktop` implements `surface_app::Application` one time, over `weave-reactive`. An app does not implement the trait.
2. It depends on `surface`, `surface-app`, `weave-reactive` and `weave-async`. It does not depend on a native host, on `weave` or on `weave-view`.
   The app gives the host and the components to the bridge, and it uses the Surface types directly. The bridge wraps no component.
3. `WeaveApp::new(wake, setup)` runs `setup` in a root scope. `setup` makes the signals and returns the view function.
   The view function returns a `surface_app::View<Action>`. `view!` makes HTML and is not used here.
4. The message of the app is `Action`, an `Rc<dyn Fn()>`. A component carries the closure that runs for its event.

### The threading rule

1. The UI thread is the only thread that reads or writes a signal.
   The signal runtime is thread-local, and `ReadSignal`/`WriteSignal` carry `PhantomData<*const ()>` so they are `!Send + !Sync` (enforced via `compile_fail` doctests). Moving or sharing a signal handle across threads fails at compile time.
2. Background work returns data. `Setup::sender` gives a `Sender<T>` to move to a thread.
   `Sender::send` puts the value in a queue and calls the wake function of the host.
   The host then calls `Application::wake` on the UI thread, and the function that the app gave to `sender` writes the signals.
3. `Setup::latest<T>()` gives a `LatestSender<T>`, a single-slot conflating channel.
   `LatestSender::send` overwrites any unread value in its `Mutex<Option<T>>` slot (dropping overwritten values outside the lock) and wakes the host only when the slot was previously empty, which fits telemetry, live queries, or snapshots where only the freshest value matters.
4. When the app ends, `send` drops the value and returns `false`. `true` does not promise that the value arrives.
5. One `wake` takes the values that are ready. A value that arrives during the call waits for the next one.
6. `Setup::notifier` gives a `Notifier` for "something changed". It carries no value: many notices before one `wake` run the receiver one time. The mark is cleared before the receiver runs, so a notice during the run gives one more run at the next `wake`.
7. The receivers run in the order in which they were registered, all inside a single `weave_reactive::batch` on each `wake`. A panic in a receiver does not stop the others, and not the later values of its own `Sender`: they were taken from the queue, and no other wake comes for them. The first panic goes on at the end of the wake.

### The hooks

1. An app registers its hooks on `Setup`. Each one is optional. Without it the bridge does what `surface_app::Application` does by default.
2. The bridge forwards `attach_queue`, `viewport_changed`, `cell_grid_fit_changed`, `layout_changed` (as `node_geometry_changed`), `close_requested`, `shortcuts`, `on_appearance_changed`, `on_display_contrast_changed`, `text_scale_from`, `on_cancel_transient`, `animation_frame` and `wake_on_redraw`. The hooks are dropped with the app, after the receivers and before the signals.
3. `attach_queue` runs in `Runtime::new`, after `setup` and before the first view. The queue is not `Send`. The bridge keeps no copy of it.
4. `after_change` runs after each `update` and after each `wake`, also when no receiver delivered data and no timer or future ran, before Surface builds the view. In one flush with several actions it runs after each action, and one view follows. It does not run for `viewport_changed`, `cell_grid_fit_changed`, `on_appearance_changed`, `on_display_contrast_changed`, `on_cancel_transient`, `close_requested` or `animation_frame`. An action that it posts runs in the same flush, so a post on each run never ends.
5. `viewport_changed` returns whether to build again. Surface does not call it again for the same size, also when the new view is refused. The hook must store its state.
6. `cell_grid_fit_changed` gets the stable ID, the columns and the rows of each character-grid node after the layout. The node needs a `surface::CellGrid`, a stable ID and a nonzero size. Surface calls it on the UI thread, inside the layout of a frame, before the paint. The first call comes after the first layout of the view, because the first view cannot know the size. It is called again only when the fit or the cell size changes, and when a grid comes back after it left the view or had no size. Surface stores the fit before it builds the view, so a refused view does not cause a call for the same fit. The hook must store its state if it needs it. `true` builds the view again before the next frame. The hook does not run `after_change`.
7. `node_geometry_changed` watches a fixed list of stable node IDs and gets each node's [`surface_app::NodeGeometry`] (bounds, clip, viewport, scroll offset, scrollable content size, and editor caret) when it changes. It backs directly onto Surface's post-layout `Application::layout_changed` rather than `animation_frame`: layout, scroll control, and text editing geometry have already settled in the same frame, and an app without the hook does zero DOM lookups and requests zero extra frames. The bridge tracks the last reported `Option<NodeGeometry>` per watched ID (deduplicating IDs in registration order), stores the new geometry before calling the hook so a rebuild with unchanged geometry never causes endless frames, and clears the stored entry when a node leaves the view so returning invokes the hook again. An absent node causes no call and no error. Returning `true` builds the view again before the next frame; like `cell_grid_fit_changed`, it runs inside a reactive batch, refreshes `title_from` only when a watched node changed, and does not run `after_change`.
8. `shortcuts` is a function of the current state. The macOS host can read the table two times for one key, so the function has no side effects and makes no signals.
9. `on_appearance_changed`, `on_display_contrast_changed` and `on_cancel_transient` run inside `batch` and return whether to rebuild the view. `text_scale_from` supplies the layout text scale (default `1.0`).
10. `Setup::wake_on_redraw` is a flag, not a function. With it, the host holds each wake until the next redraw. Wakes that arrive before that redraw run once, just before its layout. A redraw can run without a drawn frame, for example while the GPU is late, so the state that input meets can be newer than the picture on screen. While the window cannot draw, for example when it is hidden or minimized, the host limits the held wakes to about 60 runs a second. Since Surface v0.19.0 the same holds for a visible window while the GPU is late, or when the display gives no drawable for 100 ms: until then a held wake waits for the frame. The first wake after a quiet time runs at once, later wakes share the next run, and the last wake always runs. A direct `Runtime::wake` is not held. The flag does not change the notices and the values: `Sender`, `LatestSender` and `Notifier` deliver them on the next wake as before.
   The wake that a held frame runs is the same wake as without the flag. The view is built as before, once for each flush. `wake_is_urgent` is not exposed.
11. `animation_frame` forwards `surface_app::Application::animation_frame`. It gets the `AnimationFrame` of Surface (the frame time, the reduced-motion preference, the DOM and the last layout) and returns its `AnimationUpdate`: `rebuild` builds the view again, and `request_next` asks for one more frame. It runs inside `batch`, so effects and memos run once per frame. Without the hook the bridge returns the default update, which asks for nothing.
    - Surface calls it at the start of every frame that it draws, not only of the frames that the hook asked for. So the hook must not assume that its own animation caused the call, or that a paint follows.
    - `layout` is `None` in the first frame. Later it is the layout of the frame before, so it does not yet show what the hook writes.
    - In one frame the order is: a held wake of `wake_on_redraw` (receivers, `after_change`, `title_from`), then `animation_frame`, then `title_from` when the hook returned `rebuild`, then the view build, the layout, `cell_grid_fit_changed` and `node_geometry_changed`, then the paint. Since Surface v0.19.0 these steps can also run without the paint, when the host skips a frame because the GPU is late or the display gives no drawable. When input comes while a redraw is put off, the steps from `animation_frame` to the layout hooks can run without the paint. A held wake does not run then.
    - It does not run `after_change`.
    - When it writes a signal that the view or the title reads, it must return `rebuild`. Without it, both stay as they are until something else refreshes them.

### The title

1. `Application::title` returns a reference, so the bridge holds the current text. `Setup::title_from` gives the function that makes it. The bridge runs it after `setup`, in `attach_queue`, and after each `update`, `wake` (when a receiver, a timer or a future ran, also when it panicked, or `after_change` is set), `viewport_changed`, `cell_grid_fit_changed`, `node_geometry_changed` (when a watched node changed), `appearance_changed`, `display_contrast_changed`, `cancel_transient` and `close_requested`, and after `animation_frame` when it returned `rebuild`.
2. At the pinned revision, `surface-platform` reads the title when it creates the window, after `Runtime::new`. It reads it again after a wake, input and each frame that it draws, and sets the window title when it changed. A devtools snapshot shows the same title.

### State out of `setup`

1. `WeaveApp::with_state` returns a value of `setup` to the caller. The value is not part of the app.
2. A receiver can need a value that needs the sender. `Setup::channel`, `Setup::latest_channel` and `Setup::merged_channel` make the sending side first, and `Setup::receive` takes the receiver later. Values and notices that come in between wait. A dropped `Inbox` closes the channel.

### The rebuild rule

1. `weave-reactive` provides nested, panic-safe `batch` and deduplicated `memo` primitives (`memo` effects run ahead of regular effects and notify downstream readers only when `*current != next`). `WeaveApp` wraps `update`, `attach_queue`, the receivers of a `wake`, and mutating hooks in `batch`, so signal writes across an action, all receivers, or a hook flush effects and memos once. A timer and an answer have a batch each ([ADR 0028](0028-loading-and-timers.md), decision 44). The view function is not an effect.
2. `surface-app` builds the view once for each flush. A flush runs the queued messages, then builds.
   So several writes in one action give one view.
3. There can be more builds than events:
   - one input event can send several messages, and each one is a flush;
   - a build can send a cancel message, for example for a drag whose node is gone, and then it builds again;
   - a build can happen with no message, for example after a `wake`, or when `viewport_changed`, `cell_grid_fit_changed`, `node_geometry_changed`, `appearance_changed`, `display_contrast_changed`, `cancel_transient` or `animation_frame` asks for one.
4. So the view function must have no side effects, and it must not depend on how often it runs.
5. The view function builds the whole view each time.
6. Each build runs in its own scope. What the view function makes goes away with that scope.
7. `View::lifetime()` lets the bridge track the scope of each candidate without using a paint callback. A callback on the root panel previously replaced the app's own modal transform.
   - The active binding stays alive through consecutive rejected candidates.
   - Each rebuild disposes expired scopes outside the `RefCell` borrow. The outgoing scope remains available for `cancel_pointer` until replacement.
8. When the app is dropped, the bridge drops the queued values, disposes the view scopes, then disposes the root scope. Last, it drops the timers, loads and writes that are left, and ends the thread of the timers. A panic on the way does not stop that.
   `on_cleanup` runs there.

The native host does not continue after a refused view. When the view is refused after an action, a `wake`, an input or a viewport change, it prints the error and ends the app.
The old view stays usable only for a caller that drives `Runtime` itself and ignores the `Err`.

### Tests of an app

1. A value from a thread arrives only after the host takes a wake, and a test has no host. `weave_desktop::testing::Harness` is that part of a host: a wake handle that merges wakes as `WakeHandle` does, and a `Runtime<WeaveApp>` with no window. The module adds no dependency and no Cargo feature.
2. A wait has a timeout in real time and blocks on the wake channel.
3. Surface owns the general test driver: selectors, input, waits in virtual time and evidence (chrischeng-c4/surface#159). The harness adds none of these. A test uses the methods of the runtime.
4. `Harness::key_stroke(&mut self, stroke: &KeyStroke, ascii: Option<&str>) -> KeyOutcome` routes a key press in the order of the native host (wrapping `Runtime::key_stroke` with an optional ASCII layout translation). The harness still does not hold a wake for a frame, read `wake_is_urgent` or close a window.
5. `Harness::step(now_ms)` sets the clock of the runtime, draws exactly one frame, and returns whether the runtime asks for another. A test drives an animation with it, with no window and no real time.

### Surface and the workspace

1. Surface is a git dependency with one revision. An app must name each Surface crate with the URL `https://github.com/chrischeng-c4/surface` and the same `rev` as Weave. With another form of the URL or another revision, Cargo builds two copies of Surface, and their types do not match.
2. At this revision, `surface-platform` requires `wasm-bindgen` `=0.2.130`, the same version as Weave. An earlier revision required `=0.2.129`, and then Cargo could not put both in one dependency graph.
   A later Surface revision can pin another version again. Check this when the revision changes.
3. `examples/desktop` is a member of the root workspace and uses the root `Cargo.lock`. Its Surface crates come from `[workspace.dependencies]`, so the revision is set in the root `Cargo.toml` only.
   Weave and `surface-platform` both pin `wasm-bindgen` `=0.2.130`, so the example can join the root workspace.

## Consequences

- A Surface revision whose `surface-platform` pins another `wasm-bindgen` than Weave makes one graph impossible again. Then an app that uses `weave-desktop` with that host cannot also use the web part of Weave.
- The CI jobs run on Linux. They compile and test the UI of the example (`ui.rs`, with tests that run it without a window), so a Surface update that breaks the UI shows up in CI. They do not compile `main` for macOS or `surface-platform`, so CI does not check the native window host. A macOS CI job is a separate decision.
- The advisory check `cargo deny check advisories` ignores `RUSTSEC-2024-0436` (`paste`), `RUSTSEC-2026-0206` (`rustybuzz`) and `RUSTSEC-2026-0192` (`ttf-parser`). All three are unmaintained, with no known vulnerability and no safe upgrade. They come through Surface's native window and drawing crates. Remove each ignore when Surface replaces the crate. See `deny.toml`.

## Known limits

- Each change builds the whole view. There is no update of one node from one signal.
- `surface-app` stays below the bridge. Focus, scroll, text input, layout and hit testing are its behavior.
- A signal that an action, a receiver or a hook makes has no scope. It lives as long as the thread. Make signals in `setup`.
- The API does not give these to an app: subscriptions, menus, dialogs and `wake_is_urgent`.
- A native menu and a file-open handler are part of `HostConfig`, which the host needs before it makes the app. Their actions must find the state later, for example through a `OnceCell` that the app fills with the value of `with_state`.
- A list of some hundred rows is built again on each change. [The cost of one change](../operations/desktop-cost.md) has its numbers.
- A `Sender` queue has no limit; a producer that is faster than the UI grows it unless it uses `Setup::latest` (`LatestSender`) to keep only the latest value.

## The first consumer: what the API allows

The first consumer is a sidebar with a folder list, a filter, a sort order and thumbnails.
"Can" means that the current API does it. "Partly" names what is left.

| Need | State | How |
|---|---|---|
| Make a message before the app exists, for `HostConfig` (native menus, file open) | Partly | The action reads a slot that the app fills after `setup`, with the value of `WeaveApp::with_state`. Or make the signals before `HostConfig`, in a `scope` of the app. `WeaveApp` does not own those signals. |
| Create the app inside `run_with_host_config`, with `WakeHandle` and `WindowControls` | Can | `setup` is a `FnOnce` closure. It takes any value of the caller. |
| Get handles to the state out of `setup` | Can | `WeaveApp::with_state`. |
| State that holds a sender, and a receiver that needs the state | Can | `Setup::channel`, `Setup::latest_channel` or `Setup::merged_channel`, then `Setup::receive`. |
| One result, or many, from background work | Can | `Sender::send`. One `wake` runs `receive` for each ready value inside one `batch` and builds one view. |
| Latest-only telemetry or live snapshot from background work | Can | `Setup::latest` (`LatestSender::send` overwrites any unread value and coalesces wakes). |
| A "something changed" notice, for example from a folder watch or a tick | Can | `Setup::notifier`. |
| Cancel old work, or replace it by key | Can in the app, later in the bridge | Send the key or a generation with the value, and let `receive` drop an old one. An `Arc<AtomicBool>` can stop a thread. The bridge has no cancel of its own. |
| Scroll a list, or post an action from a native monitor | Can | `Setup::attach_queue`. |
| Work after each change, for example the place of native layers | Can | `Setup::after_change`. |
| The size of the window, the close request, appearance, contrast, text scale, transient cancel and keyboard shortcuts | Can | `Setup::viewport_changed`, `Setup::close_requested`, `Setup::on_appearance_changed`, `Setup::on_display_contrast_changed`, `Setup::text_scale_from`, `Setup::on_cancel_transient` and `Setup::shortcuts`. |
| Many wakes a second, for example a terminal screen with streamed output | Can | `Setup::wake_on_redraw`. The wakes run once before each frame. |
| The columns and rows that fit a character grid, for example to resize a terminal screen | Can | `Setup::cell_grid_fit_changed`. The call comes after the layout. `true` builds the view again before the next frame. |
| Laid-out node bounds, scroll offset, content size, and editor caret, for example overflow indicators on a tab strip | Can | `Setup::node_geometry_changed`. Backed by `Application::layout_changed` after layout and scroll settle; `true` builds the view again before the next frame with zero overhead when unused. |
| A window title that follows the state | Can | `Setup::title_from`. |
| Work on each frame, for example menu placement after layout, a tab indicator motion or diff scrolling | Can | `Setup::animation_frame`. It reads the DOM and the last layout, and asks for the next frame while the motion runs. |

An app does not need its own `Application` for these.
