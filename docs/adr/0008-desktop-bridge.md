# ADR 0008: a desktop bridge from Weave state to Surface views

Status: accepted as a prototype (2026-12-12)

## Context

Weave is the framework. [Surface](https://github.com/faberline/surface) is a component library with its own app loop (`surface-app`) and native host (`surface-platform`).
Weave may depend on Surface. Surface never depends on Weave.

The question for this prototype: can a native macOS app keep its state in Weave signals and draw its UI with Surface?
The later `weave-surface` crate, for a canvas island in a web page, is a different thing.

## Decisions

### The boundary

1. The crate `weave-desktop` implements `surface_app::Application` one time, over `weave-reactive`. An app does not implement the trait.
2. It depends on `surface-app` and `weave-reactive` only. It does not depend on a native host, on `weave` or on `weave-view`.
   The app gives the host and the components to the bridge, and it uses the Surface types directly. The bridge wraps no component.
3. `WeaveApp::new(wake, setup)` runs `setup` in a root scope. `setup` makes the signals and returns the view function.
   The view function returns a `surface_app::View<Action>`. `view!` makes HTML and is not used here.
4. The message of the app is `Action`, an `Rc<dyn Fn()>`. A component carries the closure that runs for its event.

### The threading rule

1. The UI thread is the only thread that reads or writes a signal.
   The signal runtime is thread-local, but the signal handles are `Send`, so the compiler does not stop a mistake.
   On another thread, a handle panics or names another signal with the same id.
2. Background work returns data. `Setup::sender` gives a `Sender<T>` to move to a thread.
   `Sender::send` puts the value in a queue and calls the wake function of the host.
   The host then calls `Application::wake` on the UI thread, and the function that the app gave to `sender` writes the signals.
3. When the app ends, `send` drops the value and returns `false`. `true` does not promise that the value arrives.
4. One `wake` takes the values that are ready. A value that arrives during the call waits for the next one.

### The rebuild rule

1. `weave-reactive` has no batching and the bridge adds none. The view function is not an effect.
2. `surface-app` builds the view once for each flush. A flush runs the queued messages, then builds.
   So several writes in one action give one view.
3. There can be more builds than events:
   - one input event can send several messages, and each one is a flush;
   - a build can send a cancel message, for example for a drag whose node is gone, and then it builds again;
   - a build can happen with no message, for example after a `wake`. The viewport and appearance hooks of Surface can ask for one too. `WeaveApp` does not override them today.
4. So the view function must have no side effects, and it must not depend on how often it runs.
5. The view function builds the whole view each time.
6. Each build runs in its own scope. What the view function makes goes away with that scope.
7. The bridge keeps two of these scopes: the current one and the one before it. There are two reasons:
   - `surface-app` keeps the old view and its bindings when it refuses a new view, so their actions must still work;
   - `cancel_pointer` can take a message of the current view, build again, and only then run that message.
8. When the app is dropped, the bridge drops the queued values, disposes the view scopes, then disposes the root scope.
   `on_cleanup` runs there.

The native host does not continue after a refused view. When the view is refused after an action, a `wake`, an input or a viewport change, it prints the error and ends the app.
The old view stays usable only for a caller that drives `Runtime` itself and ignores the `Err`.

### Surface and the workspace

1. Surface is a git dependency with one revision.
2. At that revision, `surface-platform` requires `wasm-bindgen` `=0.2.129`, and Weave requires `=0.2.130`.
   Cargo cannot put both in one dependency graph, also when the host is behind `cfg(target_os = "macos")`.
3. So `examples/desktop` is its own workspace with its own `Cargo.lock`. The root workspace excludes it.
   Its `Cargo.toml` repeats the Surface revision. Change both places together.

## Consequences

- An app that uses `weave-desktop` with a `surface-platform` host cannot also use the web part of Weave in the same graph until the two `wasm-bindgen` requirements match.
- The CI of this repository builds and tests the bridge. It does not build the example or check its dependencies.

## Known limits

- Each change builds the whole view. There is no update of one node from one signal.
- `surface-app` stays below the bridge. Focus, scroll, text input, layout and hit testing are its behavior.
- After two refused views in a row, the scope of the view that is still installed is gone. An action of that view that uses a signal of the view function then panics. Only a caller that drives `Runtime` itself can get there.
- A signal that an action or a `sender` function makes has no scope. It lives as long as the thread. Make signals in `setup`.
- The API does not give these to an app: timers, subscriptions, menus, dialogs, keyboard shortcuts, the appearance of the system, the size of the window and the other hooks of `surface_app::Application`.
- A list of some hundred rows is built again on each change. Its speed is not measured.
- A queue has no limit. A producer that is faster than the UI grows it, for example with thumbnails.

## The first consumer: what the API allows

The first planned use is a sidebar with a folder list, a filter, a sort order and thumbnails.
"Can" means that the current API does it. "Later" means that the bridge can add it without a change to the current API.
None of these points is blocked.

| Need | State | How |
|---|---|---|
| Make a message before the app exists, for `HostConfig` (native menus, file open) | Can, with one more step | Make the signals before `HostConfig`, in a `scope` of the app, and make each `Action` from them. `WeaveApp` does not own these signals. A `Sender` exists only after `setup`. An early action that needs one reads it from a shared slot that `setup` fills. |
| Create the app inside `run_with_host_config`, with `WakeHandle` and `WindowControls` | Can | `setup` is a `FnOnce` closure. It takes any value of the caller. |
| One result from background work | Can | `Sender::send` one time. |
| Many results from one task | Can | Call `send` many times. One `wake` runs `receive` for each ready value and builds one view. |
| A "something changed" notice, for example from a folder watch | Can | A `Sender<()>`. Notices do not merge in the queue: `receive` runs for each one. |
| Cancel old work, or replace it by key | Can in the app, later in the bridge | Send the key or a generation with the value, and let `receive` drop an old one. An `Arc<AtomicBool>` can stop a thread. The bridge has no cancel of its own. |
| `attach_queue` | Later | `Runtime` gives the queue after `setup`. The bridge can hand it to a function that `setup` registers. |
| `viewport_changed` | Later | A function that `setup` registers, which returns whether to build again. |
| `close_requested` | Later | A function that `setup` registers. To close the window afterward, it needs the queue. |
| `shortcuts` | Later | A function that `setup` registers, which returns the table. It runs for each key, so it must not make signals. |

Until then, an app can wrap `WeaveApp` in its own `Application`, send `title`, `update`, `wake` and `view` to it, and add the other methods.
