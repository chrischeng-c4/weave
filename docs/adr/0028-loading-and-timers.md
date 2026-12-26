# ADR 0028: data loading and timers in islands

Status: accepted (2026-12-21, [issue 141](https://github.com/chrischeng-c4/weave/issues/141), epic [140](https://github.com/chrischeng-c4/weave/issues/140)). Built so far: `scope_slot` in `weave-reactive` ([issue 143](https://github.com/chrischeng-c4/weave/issues/143)), the driver, the test clock and the timers in `weave-async` ([issue 144](https://github.com/chrischeng-c4/weave/issues/144)), the host of the browser with the re-export in `weave` ([issue 145](https://github.com/chrischeng-c4/weave/issues/145)), `load`, `Cancel` and `Calls` ([issue 146](https://github.com/chrischeng-c4/weave/issues/146)), `write` and `write_each` ([issue 147](https://github.com/chrischeng-c4/weave/issues/147)), and `http::Request` ([issue 148](https://github.com/chrischeng-c4/weave/issues/148)). For the rest see [the implementation issues](#the-implementation-issues).

## Context

An island that calls an API does its own bookkeeping today. The first larger app on Weave, [Ember](https://github.com/chrischeng-c4/ember), shows what that means:

- It keeps two numbers for each list, "requested" and "applied", so that a slow answer does not undo a newer one. One list has no such numbers.
- A request has no time limit and cannot be cancelled. A dialog stays open while the server does not answer.
- A timer does not stop with its scope. A notice that closes by itself checks a number each 250 ms.
- It has its own test clock for native tests, and the requests never run there.

The same needs exist in a desktop app. So the core must not depend on a browser.

Weave does not include the backend and does no authentication. The app gives an async function. Weave decides when it runs, how long it can take, whether its answer still counts, and when to stop it.

(Note of 2026-12-26: this was the position when this ADR was written. [ADR 0037](0037-small-backend.md), which is accepted, gives small apps a backend, and a way to call it from the desktop. Only the backend for the web is built.)

## What an app writes

This is a sketch of the API. `examples/approvals` is the full example. Names of the crate `weave-async` are re-exported by `weave`.

```rust
#[island]
pub fn Workspace() -> View {
    let (selected, select) = signal(None::<String>);

    // A list. The key says what to load; `None` is nothing to load.
    let tasks = load(move || signed_in.get().then_some(()), |(), cancel| api::tasks(cancel))
        .time_limit(Duration::from_secs(15))
        .gather(Duration::from_millis(300));

    // The selected item. Another key cancels the old request.
    let messages = load(move || selected.get(), |id, cancel| api::messages(id, cancel));

    // A write for each task: several tasks at a time, each one once.
    let decide = write_each(|d: &Decision| d.task.clone(), |d, cancel| api::decide(d, cancel))
        .on_done(move |decision, result| {
            match result {
                Ok(task) => tasks.edit(|list| replace(list, task)),
                Err(error) => set_message.set(failed(decision, error)),
            }
            tasks.reload();
        });
    // on:click=move |_| { decide.run(Decision { … }); }
    // A card reads `decide.running(&task.id)`.

    // A dialog has a scope of its own, inside the island.
    let dialog = scope_slot();
    let open = move |_| { dialog.enter(|| { /* load, write, timeout */ }); };
    let close = move |_| dialog.clear();

    // A notice that waits while the pointer is on it.
    let notice = timeout(Duration::from_secs(6), move |_| set_notice.set(None));
    // on:pointerenter=move |_| notice.pause()  on:pointerleave=move |_| notice.resume()
    …
}
```

The state is `tasks.value()`, `tasks.error()` and `tasks.running()`, three `ReadSignal`s.

The semantics below were first tried in a sketch with native tests, `crates/weave-reactive/tests/loading_design`. Issue 147 removed it, because `weave-async` and its tests take its place. A note "not in the sketch" below says that a part was designed without that trial.

## Decisions

### Where each part lives

1. **A new crate, `weave-async`, holds the core:** the driver, the timers, `load`, `write`, `write_each`, `Cancel` and the module `testing`. It depends on `weave-reactive`. For `wasm32` it also depends on `web-sys`, `wasm-bindgen` and `wasm-bindgen-futures`, which `weave` uses already.
2. **`scope_slot` goes into `weave-reactive`,** because it is only about scopes.
3. **The HTTP helper goes into `weave`,** because it is browser code and knows the base path. The core does not know HTTP.
4. **The desktop clock goes into `weave-desktop`.**

| Part | Crate | Runs in |
|---|---|---|
| `scope_slot`, `ScopeSlot` | `weave-reactive` | everywhere |
| Driver, trait `Host`, `timeout`, `interval`, `debounce`, `load`, `write`, `write_each`, `Failure`, `Cancel` | `weave-async` | everywhere |
| `testing::TestClock`, `testing::Calls` | `weave-async` | native tests |
| The browser host, `Cancel::abort_signal` | `weave-async`, only `wasm32` | browser |
| `http::Request`, `http::HttpError` | `weave`; `send` works only on `wasm32` | browser |
| The desktop host, `Harness::advance` | `weave-desktop` | desktop, desktop tests |

| Option for the core | Why not, or why |
|---|---|
| A module of `weave-reactive` | It is the shared layer, and it would save a crate. But that crate has one subject, signals, and no dependency on any target. The browser host needs `web-sys`. |
| In `weave`, only for the browser | The desktop and the native tests would need a second one. |
| **A new crate** | It needs only public functions of `weave-reactive`, so the two subjects stay apart. The cost is one more crate to publish. One function is new for it: `detached`, for decision 38. |

### The scope that cancels

5. **The owner of a load, a write or a timer is the running scope,** as for `event_source` ([ADR 0019](0019-server-sent-events.md)). There is no second concept of a lifetime.
6. **`scope_slot()` makes a scope that is smaller than an island.** The slot belongs to the scope that makes it. It holds one scope at a time.
   - `enter(f)` ends the scope in the slot and runs `f` in a new one. It gives `Some` of the result of `f`.
   - `clear()` ends the scope in the slot.
   - The end of the owner ends the scope in the slot. After that `enter` does not run `f` and gives `None`.
   - `f` or a cleanup can enter or clear the same slot. The slot never holds two scopes, and no borrow is held while code of the app runs. When `f` enters or clears the slot itself, the outer scope stays: it takes the slot when `f` returns. The scope that was in the slot then ends. Its cleanups cannot take the slot back: there `enter` gives `None` and `clear` does nothing, so a cleanup that always enters again does not go on without end. The effects in a slot stop with those of its owner, before the cleanups of the owner run.
   - `ScopeSlot` is `Copy`, so several handlers can hold it. (In the sketch it is only `Clone`: a `Copy` one needs the private part of `weave-reactive`.)
7. **The key of a load is the scope of "the selected item".** Another key ends the request of the old one. So the most common case needs no slot.

| Option for a smaller scope | Why not, or why |
|---|---|
| `Scope::child()`, or a plain `scope()` in the handler | An event handler runs outside any scope, so the child has no parent there. It leaks when nobody disposes it, also after the unmount of the island. |
| A token that the app makes and passes to each load | A second lifetime beside the scope. The app must cancel it by hand in each path, which is the problem of today. |
| An `effect` that makes the load | It works today, because an effect ends what it made before it runs again. But the signals of the state go too, so a reader outside the effect panics. |
| **A slot that is made in the island and used in handlers** | The slot knows its owner before the click. The next `enter` and the unmount both clean up. |

Existing scopes work as they are: a factory branch of `show()` or a `fallback` closure, an item of `<For>`, `mount_owned`. One does not: **the children of `<Show>` are built once and hidden, so their scope goes on.** A load there is not cancelled when the branch hides. Use `show(when, || …, || …)` or a slot. The documentation of `load` must say this.

### The state

8. **The state is three facts: `value`, `error` and `running`.** Each has its own signal. One batch writes all three.

| `value` | `error` | `running` | Meaning |
|---|---|---|---|
| no | no | no | Nothing to load: the key is `None` |
| no | no | yes | The first load |
| no | yes | no | The first load failed |
| no | yes | yes | It failed, and a new try runs |
| yes | no | no | Up to date |
| yes | no | yes | Old data, a reload runs |
| yes | yes | no | Old data, the last reload failed |
| yes | yes | yes | Old data, the last reload failed, and a new one runs |

All eight cases happen, so a type that has exactly these eight is the right one.

| Option for the state | Why not, or why |
|---|---|
| `enum { Loading, Ready(T), Failed(E) }` | It cannot say "old data, and a reload runs", which the app needs. |
| `enum` with more variants: `Reloading(T)`, `Stale(T, E)`, … | It needs eight variants for the same facts. A view that only wants the list must match on five of them. |
| A struct with the three facts in one signal | The same facts, and one read gives all. But the start of each reload runs every reader again: the list is cloned and compared though it did not change. |
| **Three signals** | A list reads only `value`, a spinner only `running`. A batch keeps them consistent. `weave` has no way to read a part of a signal without a `memo`, which would copy the value. |

9. **`T` must be `PartialEq`.** An answer that is equal to the value writes nothing, so nothing is drawn again. `<For>` and `memo` ask for the same.
10. **An error keeps the value. A good answer removes the error. The start of a reload keeps both.**
11. **The error is `Failure<E>`:** `Failed(E)` with the error of the function, or `TimedOut`. `E` is a type of the app.
12. **Another key forgets the value and the error,** in the same batch. The messages of one thread must not stand below the title of another. To start again with an empty state for the same item, put a counter into the key.

### Load

13. **`load(key, fetch)`.** `key` is a closure that gives `Option<K>` and is tracked like an effect. `fetch(key, cancel)` gives a future. `K` is `Clone + PartialEq`. The same key again is no trigger. The function must be safe to call many times: a trigger, an edit and a retry call it again. An API that reads with a POST can be a load. Anything that changes data is a `write`.
14. **`Load` is a `Copy` handle,** as a signal is. After the end of its scope, `reload` and `edit` do nothing. A read of its signals panics then, as for each signal.
15. **A request never starts at once.** It starts in a later step of the driver, so an island hydrates with the state that the server wrote, and settings after `load(…)` count for the first request. `running` is `true` from the start when there is a key.
16. **One load has at most one request at a time.** This gives the order of the answers:
    - A trigger while nothing runs starts a request.
    - Triggers while a request runs give one more request after it. That one starts after the last trigger, so it sees what caused it.
    - The answer of the running request is used.
    - Another key, or the end of the scope, cancels the request. Its answer is never used.
    - So after a trigger, the screen can first show an answer that is older than the trigger, and then the new one, with `running` still `true`. That answer is newer than the value it replaces, so nothing goes back in time. When the app has changed the value itself, that is an `edit`, and decision 18 keeps the older answer out.
    - Code of the app can run at the end of a call: a function of `on_cancel`, or the drop of the future. It can call `reload` and `edit`, change the key, or end the scope. The load still has one request, and an error of the old key is not written to the new one.
    - The drop of an old value, error or key is code of the app too, in a load and in a write. It runs after the last write to the state, so it can do the same. A load whose key changed looks at its key once more after such a drop.

| Option for the order | Why not, or why |
|---|---|
| All requests run, and a number drops the late answers (Ember today) | Each list needs the numbers. Many triggers are many requests at once. |
| A trigger cancels the running request and starts a new one | With triggers that come faster than the answers, no answer ever arrives. The server does the work for nothing. |
| **One at a time, and one more after it** | No answer can be late, and data arrives under constant triggers. A new trigger waits for the running request, at most for its time limit. |

17. **`gather(window)`** makes a `reload` wait for `window` after the first trigger. More triggers in that time join it. The window does not start again with each trigger, so a steady flow does not hold it back. The first load and another key do not wait. The default is no window: triggers in one step join anyway.
18. **`edit(f)`** changes the value in place, for example with the answer of a write. A request that is on its way does not know the change, so it is cancelled and starts again. Without a running request, `edit` starts none. Without a value it does nothing, and the first load goes on. Edits that come faster than the answers hold the answers back: the value is then the last edit, and `running` stays `true`. For a stream of events, call `reload` with `gather` in place of `edit`.
19. **No retry by default.** `retry(f)` takes `Fn(&Failure<E>, u32) -> Option<Duration>`: the error, the number of the failed tries, and the time to wait, or `None` to stop. So the app can use `Retry-After`. While the load waits, `running` stays `true`, and `error` changes only when it gives up. `reload` during the wait starts now and counts again from zero. Another key ends the wait. A trigger that comes during a request takes the place of a retry: when that request fails, the error is written, `f` is not asked, the count starts again, and the next request follows as decision 16 says. So constant triggers do not hide a failure. (Not in the sketch.)
20. **Nothing else triggers.** There is no reload when the page gets the focus or the network comes back, no cache, no store for the page and no error screen. An app that wants one of them calls `reload` in its own listener, or writes a `shared_signal` in an effect.

### Write

21. **`write(send)`** gives a `Copy` handle with `run(input) -> bool`, `on_done`, `cancel`, `time_limit`, and the three signals of decision 8. [ADR 0030](0030-files-over-http.md) adds a fourth, `progress`, and `progress(&key)` to `write_each`.
22. **A write is never sent again by Weave.** `send` is called in one place only: in `run`, one time for each `run` that gives `true`. (When `send` itself ends the scope, `run` still gives `true`: the request is on its way.) `Write` has no `retry`, no `reload`, no `gather` and no key, so there is no setting that could do it. A test and a `compile_fail` example keep it so. (`cancel`, `time_limit` and the example are not in the sketch.)
    - A time limit does not say that the server did nothing. The state is `TimedOut`, and the app should load again to see.
    - `send` can call `cancel` for its own run. `run` still gives `true`, because `send` was called, but the future that it gives is dropped and never polled. (Not in the sketch.)
    - The browser itself can repeat a request on a broken connection, which Weave does not see. A server that must not do a thing twice needs a key for the request from the app.
23. **`run` gives `false` while the last one runs.** This is the double click. For several things at a time there is `write_each`.
    - **`write_each(key, send)`** is one write for many things. `key` gives the key of an input, from `Fn(&I) -> K`. One key runs once at a time, and different keys run together. `run(input)` gives `false` while the same key runs.
    - `running(&key)` gives `Option<I>`: the input that is on its way for this key. So a card can show which action runs, and not only that one runs. It is tracked, and `K` is `Clone + PartialEq`. All keys share one signal, so each start and end runs the readers of all keys again. That is cheap for the clicks of a user, and a `memo` around it stops what follows. One signal for each key would need a rule for when it goes.
    - It is made in the island or in the slot of a session, not in the item. When a filter takes the card away, the write goes on and `on_done` still gets the result.
    - It has `on_done`, `time_limit` and `cancel(&key)`. It has no signals `value` and `error`, because there is no single last result: `on_done` gets each one with its input. The rules of decisions 22 and 24 to 26 are the same. (`cancel` and `time_limit` are not in the sketch.)

| Option for many writes | Why not, or why |
|---|---|
| One `write` in the scope of each item | The scope ends when the item leaves the list. A write that then fails tells nobody. |
| One `write` in the island | The second task must wait for the first. |
| A `write` that takes any number of runs | A double click sends twice, and the app must keep the set of the running ones, as Ember does today. |
| A map in the app from the key to a `write` in a scope of its own | It works with the parts above. But the app must decide when each entry goes, which is the bookkeeping that this design removes. |
| `write` always with a key | One function less. But a dialog with one button then needs a key, and it loses the signals `value`, `error` and `running`. |
| **`write_each`, beside `write`** | Each has the state that fits. Both use the same call, limit and cancel. |

24. **`run` starts at once and clears the last `value` and `error`.** It is a call from an event, so the state needs no later step. `send` is called in `run`, and the future that it gives is polled in the next step of the driver. `T` needs no `PartialEq`.
25. **`on_done(f)`** runs one time for each result, also for a time limit, inside the batch of the state. `f` gets `&I` and `&Result<T, Failure<E>>`: the input says which thing it was, and `TimedOut` has nothing from the app. So `I` is `Clone`. Put a large input into an `Rc`. It can reload a list, close its own dialog, and call `run` again: the state is then that of the newer run. `value` and `error` get the result after `on_done`, in the same batch. A panic of `on_done` does not change that: the state gets the result, its readers run, and then the panic goes on as decision 49 says. One limit: when the caller has a `batch` of its own around the driver, the panic leaves that batch, which then forgets the readers that wait. The signals are right, but a reader runs only at the next change. So a host puts its own batch inside `Driver::enter`: a panic of `on_done` or of a function of `on_cancel` waits for the end of `enter`, which is after that batch. `WeaveApp` does this for each action and hook. Its driver runs outside such a batch (decision 44).
26. **The end of the scope does not cancel a write.** The request goes on to its answer or its time limit, and nobody is told.
    - `cancel()` stops the call as in decision 28. `running` is then `false`, `value` and `error` stay empty, `on_done` does not run, and `run` works again. `cancel(&key)` does the same for one key: `running(&key)` is `None`, and the key is free. The server can still have done it, as after a time limit. After the end of the scope, both do nothing. A call when nothing runs does nothing too: the last result stays.
    - A function of `on_cancel` runs before the call is over, at a cancel and at the time limit. So `run` gives `false` there, for the same key. `on_done` is the place to run again after a time limit. (Not in the sketch.)
    - Reason: to cancel does not undo what the server did. It can stop a request that the user believes is sent: a click on "Approve", then a change of the screen.
    - So the function of a write takes what it needs from its input. It must not read a signal of its scope after an `await`: that scope can be gone.
    - Where the answer matters after the dialog closes, make the write in the island, not in the dialog. An example is a new API key: the answer has the key, and the server shows it only this one time. The old key does not work any more. When the dialog owns the write and closes first, nobody gets the new key, and it is lost.
    - The place of the write removes only this one cause. The answer is also lost when the island ends (another page, a sign-out) and at the time limit, and the server may have changed the key. For such a write the app warns before the user leaves while it runs. After `TimedOut` or a lost connection it says that the old key may not work any more, and offers to make another one.
    - On the desktop, the end of the app drops it.

| Option at the end of the scope | Why not, or why |
|---|---|
| Cancel, as for a load | One rule for both, but it loses a write that the user made. |
| Go on and call `on_done` | Its signals are gone, and it would panic. |
| **Go on in silence** | The write arrives. The app decides by the place of the `write` who hears the answer. |

### The cancel signal

27. **The function of the app gets a `Cancel`.** Weave also drops its future. Both are needed: the drop makes sure that no code after an `await` runs, and the signal stops what the future only waits for.
    - `is_cancelled()` and `on_cancel(f)` work everywhere. `f` runs at once when it was cancelled before.
    - `abort_signal()` gives a `web_sys::AbortSignal` for `fetch`. Only on `wasm32`. (Not in the sketch.)
    - `flag()` gives a `CancelFlag`, which is `Send + Sync`, for a thread of a desktop app. (Not in the sketch.)
28. **The order at a cancel:** the flag, then the functions of `on_cancel` in the order in which they were added, then the drop of the future. No borrow of Weave is held. A panic in one of these functions stops none of that: the others run, the future is dropped, and at a time limit the result is written and `on_done` runs. A load goes on too: with its new key, or with the edit and a new request. The limit of decision 25 holds for a change of the key too, because the key is followed in an effect: the other effects that wait then are forgotten. A panic in the function of `retry` counts as `None`. Then the first panic goes on. (Not in the sketch.)
29. **After an answer the signal does nothing.** The functions of `on_cancel` are dropped, and a later `on_cancel` keeps nothing.
30. A future that ends its own scope while it runs is dropped at its next `await`. Until then, a read of a signal of that scope panics, as in decision 10 of [ADR 0019](0019-server-sent-events.md).

| Option for the signal | Why not, or why |
|---|---|
| Only drop the future | Enough for Rust code. But a dropped `JsFuture` does not stop its `fetch`: the browser goes on and the connection stays in use. |
| A signal in a thread-local value | No argument. But after an `await` another task ran, and the value is a different one. |
| **An argument, and the drop** | It is visible in the type of the function. An app that ignores it still gets the right order. |

A function with its own `fetch` looks like this (a sketch):

```rust
async fn tasks(cancel: Cancel) -> Result<Vec<Task>, ApiError> {
    let token = id_token().await?;               // just before each request
    let init = RequestInit::new();
    init.set_signal(Some(&cancel.abort_signal()));
    …
}
```

### The time limit

31. **Each call has a time limit: 30 seconds for a load, 60 for a write.** The app sets another with `time_limit`. `Duration::MAX` is none, for example for a large upload. A future that panicked then never ends its call: a write stays busy until `cancel`, and a load until another key, or an `edit` when it has a value. The 60 seconds are those of an enhanced form.
32. The limit covers the whole async function, also the time to get a token. It starts when the function starts. Each try of a retry has its own.
33. At the limit, Weave cancels the call as in decision 28 and writes `TimedOut`. When the answer and the limit come in the same step, the answer counts.
    - A future that wakes itself during its own poll, at or after its limit, is cancelled and written as `TimedOut`. Such a future is always ready first, so the timer of the limit would never run (decision 43). The other timers go on after that. A future that something else woke is not concerned, so the order of decision 43 stays. Only the waker of the poll is watched: a future that keeps an older waker and calls it is not found. (Not in the sketch.)

### Timers

34. **`timeout(after, f)`, `interval(every, f)` and `debounce(after, f)`** give `Copy` handles. Each stops at the end of its scope. (`interval` and `debounce` are not in the sketch.)
35. `timeout` and `interval` give a `Timer`:
    - `pause()` stops the time and keeps what is left. `resume()` goes on with it.
    - `restart()` starts with the whole time, also after a timeout ran. So a notice can also give the whole time again. It ends a pause: the timer runs, and a later `resume` does nothing.
    - The function gets its own `Timer`: `timeout(after, move |timer| …)`. It can call `restart` on it. The timeout then runs again after the whole time, and an interval has its next tick one `every` later. Without the argument the app would need a cell, because the timer is not there yet when its function is made.
    - This is needed for a notice that appears below a pointer that does not move: a browser can send no `pointerenter` for it. So the function looks at the pointer when the time is over, and restarts while the pointer is on the notice.
    - `cancel()` stops it for good: its function is freed, and `resume` and `restart` then do nothing. A second call of `pause`, `resume` or `cancel` does nothing.
36. **An interval that is late runs one time,** not one time for each tick that it missed. The next tick is a multiple of `every` from its start. An interval of zero is one millisecond.
37. **`Debounce<V>::call(value)`** runs `f` with the last value when no call came for `after`. `flush()` runs it now when a value waits. From inside `f` it does nothing, and a new value waits its time. `cancel()` drops the value. The end of the scope drops it too: an app that must not lose it calls `flush` before.
38. **Each callback runs in a `batch`,** outside any scope and with no reader. A signal or a timer that it makes has no owner, as in an event handler. Use a slot there. A future is polled in the same way. `weave_reactive::detached` gives this: a test can call `advance` inside a scope, and that scope must not own what a callback makes.
39. Made outside a scope, a timeout runs one time, and an interval runs until `cancel`. After a timeout ran, its function is freed, and `restart` does nothing. In a scope it stays until the scope ends, because `restart` needs it. A load, a write or a debounce outside a scope stays as long as the page, as a signal does. Make it in the island, or in a slot, not in an event handler: a handler that makes one for each click keeps each one. `cancel` of a debounce drops only the value, so that the handle works on, inside a scope and outside. A timeout that is paused outside a scope and never goes on stays too.
40. A hidden page slows its timers, and the browser decides how much. Weave does not pause them. A timer can be late, never early.
    - The time is `performance.now`, and browsers differ in whether it counts the sleep of the computer. After a sleep, or when a page comes back from the back/forward cache, a timer can be due at once.
    - A time limit can then end a request that would still get its answer. The state is `TimedOut`, and the old value stays. An answer that is already there counts first. Weave does not load again by itself: an app that wants that calls `reload` on `pageshow`.

### The clock

41. **One driver for all platforms, and a small host for each.** The driver holds the timers, sorted by the time and then by their number, and the futures. It polls the futures itself. A host gives only this (a sketch):

```rust
pub trait Host {
    /// The time since any fixed point. It never goes back.
    fn now(&self) -> Duration;
    /// Run the driver at this time. A new call replaces the last one.
    fn wake_at(&self, due: Option<Duration>);
    /// Asks for a run of the driver soon, from any thread.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync>;
}
```

A driver that keeps a timer is not freed when the last `Driver` of it is dropped: the timer holds the driver. `Driver::clear` empties it, and a host calls that at its end.

The browser host does not release its driver (issue 145). The driver is the one of the page, is made at its first use and lives as long as the page. The end of a scope, also the unmount of an island, removes the timers of that scope, so then no timer of that scope holds anything and no `setTimeout` is set for one. What stays is a timer without a scope, which lives as long as the page by decision 39. A release would have no caller. On the desktop an app ends while its thread goes on, for example in a test with many apps. So `WeaveApp` empties its driver at its end, with the public `Driver::clear`.

A host makes a `Driver::new(host)`. `driver.enter(f)` makes it the driver of the thread while `f` runs: a timer that `f` makes keeps it. `driver.run()` is one run of decision 43.

| Option | Why not, or why |
|---|---|
| `spawn_local` and `setTimeout` for each thing, with `cfg` for tests (Ember today) | The native tests check other code than the browser runs. `spawn_local` gives no way to drop a future. |
| A runtime such as `tokio` with its paused clock | It does not run in the browser with timers, and it is a large dependency for a desktop app. |
| **An own driver, about 150 lines** | The order of timers and answers is the same everywhere, and a native test checks it. A `JsFuture` works in it: it only needs a `Waker`. |

| Where | Host | Time |
|---|---|---|
| Browser | `performance.now`, one `setTimeout` for the next due time, a microtask for `waker` | real |
| Server | none | nothing runs |
| Native test | `testing::TestClock` | moves only when the test says so |
| Browser test | the browser host. The page clock in `weave-browser-test` replaces `performance.now`, `Date.now` and `setTimeout` with any delay above zero | the page clock of the test |
| Desktop app | `Instant`, one thread that sleeps until the next due time and calls the wake function of the app | real |
| Desktop test | `TestClock`, and `Harness::advance`, which wakes and draws the app at each due time | moves only when the test says so |

The page clock that the tests of [ADR 0026](0026-new-version-signal.md) had was not enough: it did not replace `performance.now`, and it left timers below one second real. `weave_browser_test::CLOCK` takes its place, also for those tests. A `setTimeout` without a delay stays real: it only waits for a turn of the browser, as the run of decision 43 does after 1,000 steps.

42. **The host of a thread is a value that is set for a time,** as the owner of a scope is. In the browser it is there from the start. `WeaveApp` sets its own while its code runs, so two apps in one test thread do not mix. A timer keeps the driver that it was made with.
43. **The order is the same on each host: poll the futures that are ready, run one timer that is due, and start again.** So an answer that one timer gives counts before the next timer, also when that is the time limit. One run on a real host reads the time once: a timer that is set during the run counts from that time. It stops after 1,000 steps and asks for another run, and the browser gets its turn between the two. So neither a timer of zero that sets itself again nor a future that wakes itself blocks the page. A future that wakes itself without an end holds back every timer: it is always ready first. The time limit of its own call still works, by decision 33, and ends that. The stop does not change the order. A step is one poll of one future or one timer. To ask for another run, the driver calls `wake_at` with a time that is not later than now, not `waker`: a microtask would not give the browser its turn. For the same reason a future that is woken during a run does not call `waker`. (The real hosts and this stop are not in the sketch.) A time that is longer than `setTimeout` can take, about 24 days, is split.
44. **On the desktop, `WeaveApp::wake` runs the driver** after the batch of the receivers and before `after_change`. The run has no batch around it: each callback has its own, as on the other hosts. With one batch for the whole run, an effect that cancels the next timer would be too late, and decision 43 would not hold. (An earlier text of this decision asked for one batch.) `Driver::run` says whether it did something. The title follows a wake that delivered or ran something. `after_change` follows each wake, also an empty one, as before ([ADR 0008](0008-desktop-bridge.md)). After a panic in a receiver, a timer or a future, the rest of the wake still takes place, also the other receivers, and then the first panic goes on. A timer or an answer then builds the view as a message of a thread does. This needs no change in Surface. The wake is the one that a `Sender` uses, so with `wake_on_redraw` it waits for the next frame, and in a hidden window the host runs it at most about 60 times a second. A load of the view function would start again at each build: make it in `setup`.
45. **A future of the desktop** can wait for anything that takes a `Waker`, for example a channel from a thread, or a task of a `tokio` runtime that the app starts. Weave brings no HTTP client for the desktop.

### Tests of an app

46. **`TestClock::install()`** sets the clock of the thread until it is dropped. `advance(time)` goes from one due time to the next. At each, it first polls the futures that are ready, then runs one timer, and so on, in the order they are due. A timer that a timer sets runs too, when it is due in that time. `run_due()` is `advance` of zero. `testing::kept()` gives the number of timers, futures and handles, to check that nothing is left. (`kept` is not in the sketch.)
    - A `WeaveApp` that is made while a `TestClock` is installed uses that clock in place of its own, so that decision 42 does not hide it. Two apps under one `TestClock` share it, and apps under two do not. `Harness::advance` moves the clock of its app.
    - `TestClock::current()` gives a `ClockHandle` of the newest clock of the thread. The app takes it when it is made. Through it, a future that a thread wakes calls the wake function of the app, as on the real host.
    - `Harness::advance(time)` first takes a wake that waits. Then it goes from one due time to the next, and at each it wakes and draws the app until nothing is due. A wake that a timer causes, for example through a `Sender`, is taken at the same time. Without a `TestClock`, `Harness::advance` panics with a message.
    - `TestClock::advance` runs the timers too, but the view, the title and `after_change` do not follow it: use `Harness::advance`.
    - The end of the last app of a clock drops what the clock still keeps, as the end of an app does on the real host. While another app uses the clock, the writes that still run stay until then.
47. **A test decides the order of the answers.** `Calls::new().function()` is a function for a load or a write. `next()` gives the oldest call that the test has not taken: its input, its `Cancel`, and `answer(result)`. The test can hold several calls and answer them in any order. Nothing depends on the speed of the machine.
48. A callback that sets a timer of zero without an end would hold `advance`. So would a future that always wakes itself. After 100,000 steps at one time it panics with a message. (Not in the sketch.)
49. Without a `TestClock`, a native test sees what the server does: nothing runs.
    - A panic in a callback or a future goes to the caller of `advance`, as from an effect, and the clock stays usable. Other futures that were ready in the same step are polled at the next `advance`, so no answer is lost. A load whose future panicked gets `TimedOut` at its limit. A `write` whose function panics in `run` can run again. In the browser, a panic in WebAssembly ends the app, as today: on `wasm32` it aborts, so no `catch_unwind` and no `Drop` of a run takes place, the run stays marked as going on, and the driver of the page does nothing more.

### During server rendering

50. **Nothing runs.** The server has no host. `fetch` and `send` are never called, no future is made, no timer is kept, and `run` gives `false`. The function `key` runs one time, as the other effects of an island do in a render.
51. **The state is that of the browser before the first request:** `value` and `error` are empty, and `running` is `true` when there is a key. So the server writes the loading view, and the hydration finds the same nodes.
    - This holds when `key` gives the same on both sides at the first build. So it must depend only on the props and on signals whose first value is fixed. A login from `localStorage` is not known to the server: write it to its signal in `on:mount` ([ADR 0007](0007-island-mount-hook.md)), and the key changes after the hydration. Otherwise the nodes differ, and the island is built again.
52. A page that needs its data in the HTML loads it in the page function, or with `<Suspense>` ([ADR 0018](0018-streaming-suspense.md)). This does not change.

### Requests over HTTP

53. **`weave::http::Request`** is a small helper for the function of the app. The core does not need it (a sketch):

```rust
let task: Task = Request::post("/api/v1/tasks/7/decide")
    .header("authorization", &format!("Bearer {token}"))
    .json(&decision)
    .send(&cancel)
    .await?
    .json()?;
```

   - [ADR 0030](0030-files-over-http.md) adds `put`, `multipart/form-data`, the bytes and headers of the answer, and `send_with_progress`. The rules here stay.
   - `get`, `post`, `patch` and `delete`. A path with one leading `/` gets the base path. It sends JSON and gives the text of the answer, also an empty one. An empty answer is not JSON: do not call `json` for a 204.
   - The answer is a `Response` with `status`, `text` and `json`. Only a status from 200 to 299 gives one. A redirect is followed.
   - `json` of a request sets `content-type`, unless the app sets it. A header that is set two times has the last value.
   - `HttpError` has `Network`, `Status` and `Decode`. `Network` is also a request that the browser refuses to make, for example because of a header name that is not valid. `Decode` is also a body of the request that cannot be written as JSON: nothing is sent then. `Status` keeps the status, the body and `retry_after: Option<Duration>`, from seconds or from a date. The date has one of the three forms of RFC 9110: the one that servers must send, such as `Sun, 06 Nov 1994 08:49:37 GMT`, and the two old ones. The time is counted from the clock of the browser. A date that is over is zero. Any other text is `None`. `HttpError::json::<B>()` reads the body as the error type of the app.
   - It adds no header of its own for a login and never sends twice.
   - On another origin the browser hides `Retry-After`, unless the server lists it in `Access-Control-Expose-Headers`.
   - On another target than `wasm32`, `send` gives an error. A native test uses `Calls`, or makes an `HttpError`.
54. **A `#[server]` function works in a `load` and in a `write`.** Its call gets an `AbortController` that aborts when the future is dropped, so it needs no `Cancel` in its arguments. Both use the same code for the `fetch`.

| Option | Why not, or why |
|---|---|
| Only document how to write a `fetch` | Each app writes the same 60 lines, and the abort is easy to forget. |
| A client with a base URL, a login and hooks | Weave does no authentication, and an app has its own rules. |
| **One request, one error type** | It covers the four methods and the three things that an error must keep. |

### `event_source` and `new_version`

55. **`event_source` does not change.** It has no timer. Its `setTimeout` calls only free closures or write a state in a later task.
56. **`new_version` can use the driver later,** in an issue of its own. It has two timers by hand, for the next question and for the 10 seconds limit. Its rules are a pure function with tests already, so the gain is less browser code and a native test of the whole watcher. Four points need care:
    - the watcher belongs to the page and not to the island that starts it, so its timer needs a scope that is never disposed;
    - its browser tests replace `Date.now` and count the timers of the page;
    - it asks only while the page is visible, and it uses the time of day, so that the sleep of the computer counts. The driver does neither, so the watcher keeps its own `Date.now` and its listeners;
    - an app that uses only `new_version` then gets the driver in its `.wasm` file. Measure it.
57. The two work together with a load without new code: a handler of `event_source` calls `reload`, and `gather` joins many events into one request.

### Sign-out and another account

58. **The time of one sign-in is a scope in a `scope_slot`.** There is no new part for it. The loads, writes and timers of the account are made in the slot (a sketch):

```rust
let slot = scope_slot();
let (account, set_account) = signal(None::<Account>);
let (session, set_session) = signal(None::<Session>);   // handles made in the slot; `Session` is `Copy`

effect(move || {
    let account = account.get();
    set_session.set(None);
    slot.clear();               // loads and timers end, writes go on in silence
    if let Some(account) = account {
        set_session.set(slot.enter(|| Session::new(account)));
    }
});
// Signing out, also from `on_done` after a 401: set_account.set(None)
```

   - The write of the old account goes to its end, and `on_done` does not run. A late answer writes nothing into the state of the new account. The old handles do nothing.
   - **The change is an effect, and an event only writes `set_account`.** `on_done` runs in a batch. When it clears the slot itself, a memo of the view that waits in this batch then reads a signal that is gone, and panics. In the effect, the memos ran before, and the view runs again before the effects inside it. The sketch has a test of a sign-out from `on_done`.
   - Each write of `account` starts a new session, also with the same value. So a new token must not write it.
   - The view reads the handles only through the signal of the session. A part of the view that keeps an old handle panics when it reads it after `clear`. A `show()` on "signed in" alone is not enough: from one account to another, its condition stays `true`.
   - **Weave does not know whose login a request carries.** A write that gets its token after an `await` can get the one of the new account, or none. So the input or the closure of `send` has the account, and the function gets the token of that account or gives an error. A login in a cookie has the same problem: the browser takes the cookie of the moment when it sends. A write that was sent already is safe. The body of an `async fn` first runs in the next step of the driver, so a write that starts just before the sign-out may not be sent yet. The server can compare the account in the input with the login. Or the app changes the cookie only after its writes are done, which can take until their time limit.

| Option | Why not, or why |
|---|---|
| The account in the key of each load, and one write for all accounts | The loads are right. But `on_done` then tells the new account about the old one, unless each one compares. |
| Cancel the writes at the sign-out | It loses what the user did just before. |
| **A slot for the sign-in** | One place ends everything, and the rule for writes is decision 26 as it is. |

## The needs of the epic

| Need | Decision |
|---|---|
| Cancel with a scope smaller than an island | 5 to 7 |
| A time limit for each request | 31 to 33 |
| A late answer is dropped | 16 |
| "Old data, a reload runs" and "old data, the last reload failed" | 8 to 10 |
| The app gives an async function and gets a cancel signal | 13, 27 |
| GET, POST, PATCH, DELETE; an error keeps the status, the body and `Retry-After` | 53 |
| Several triggers run once, and the last one always runs | 16, 17 |
| A timeout that pauses and keeps the time left | 35 |
| A test clock in native tests | 46, 47 |
| No store, cache, reload on focus or reconnect, default retry, retry of a write, error screen or load on the server | 19, 20, 22, 50 |

## Left out

- **The value of an old key while the new one loads,** for example for a list with a filter. It is a setting that can come later without a break.
- **A first value from the props of the island,** so that a page with data in its HTML does not load again. It comes later (decision of the maintainer).
- **Paging, and a stream as the answer.** The progress of an upload was left out here too. [ADR 0030](0030-files-over-http.md) adds it.
- **A request that goes on when the page closes** (`keepalive`).
- **A public `spawn` or `sleep`.** A `write` runs an async function from an event.

## Consequences

- An app removes its request numbers, its timer numbers and its test clock.
- `weave` gets new names. An app that has a function `load` or `write` and imports `weave::*` keeps its own.
- An app that uses none of it should have none of it in its `.wasm` file. The issue of the browser host measures this.
- A second lifetime rule exists: a load ends with its scope, a write does not.
- The native tests check the logic. They do not check the browser host and the abort of a `fetch`: browser tests do.

## The implementation issues

In this order. 1 and 2 need nothing and can run at the same time. 3 and 4 need 2, and 4 also needs 3 for its browser test. 5 needs 1 and 4. 6 and 7 need 5 and can run at the same time. 8 needs all before it, apart from 7. 9 needs 6. Each issue also updates `docs/architecture.md`, and removes the word "planned" there for its part.

### 1. `scope_slot` in `weave-reactive`

- [ ] `enter` ends the scope before: its cleanups run before the new function starts.
- [ ] The end of the owner ends the scope in the slot. `enter` then gives `None` and does not run the function.
- [ ] `enter` works in an event handler, where no scope runs, and the scope still ends with the island. A browser test unmounts an island with an open slot.
- [ ] A cleanup or the function itself can call `enter` and `clear`: one scope stays, nothing panics.
- [ ] A signal read in `enter` does not subscribe the effect that calls it.

### 2. The crate `weave-async`: driver, test clock and timers

- [ ] Timers run by due time, then by age. A timer that a timer sets runs in the same `advance` when it is due.
- [ ] `pause`, `resume`, `restart` and `cancel` work as in decision 35, also after the timer ran and after the end of the scope. `restart` ends a pause, and a later `resume` changes nothing.
- [ ] The function of a timer gets the timer and can restart it. A notice of 6 seconds that looks at the pointer stays while the pointer is on it, without any pointer event, and goes away after it left. An interval that restarts itself has its next tick one whole time later.
- [ ] An interval that is late by five ticks runs one time, and its next tick is on the old grid.
- [ ] `debounce` runs with the last value. `flush` and `cancel` work. The end of the scope drops the value.
- [ ] The end of a scope stops its timers. A callback can end its own scope.
- [ ] A timeout outside a scope frees its function after it ran.
- [ ] Without a host nothing runs and nothing is kept: a test renders an island 1,000 times, and `testing::kept()` is zero.
- [ ] An endless timer of zero and a future that always wakes itself panic with a message in `advance`. After a panic in a callback, the clock still works, and another future that was ready in the same step is still polled.
- [ ] A test host with a time of its own shows decision 43: a run stops after 1,000 steps, asks for another one, and the order is that of `TestClock`.

### 3. The browser host, and the re-export in `weave`

- [ ] First, `weave-browser-test` gets the page clock of decision 41. The browser tests of ADR 0026 use it and pass.
- [ ] In headless Chromium, with that clock: a timeout, an interval and a pause work in an island.
- [ ] An unmount and a form swap stop the timers of the island: the page has no `setTimeout` left. The driver sets one for the next due time and none when no timer is left.
- [ ] A timer of zero that sets itself again does not block the page: a click still works.
- [ ] A time of 30 days does not run at once.
- [ ] `examples/hello`, which uses none of it, has the same imports and exports in its release `.wasm` file as before. The issue notes the size.

### 4. `load`, `Cancel` and `Calls`

- [ ] A test for each row of the table in decision 8.
- [ ] Another key cancels, forgets the value and drops the old answer. The same key does nothing. `None` clears the state.
- [ ] Five triggers during a request give one more request, and the answer of the first is used. With a trigger in each step, answers still arrive.
- [ ] An `on_cancel` function that reloads, changes the key (also during a change of the key) or ends the scope, and a function that ends its own scope: never two requests, no panic.
- [ ] `gather` waits from the first trigger.
- [ ] The time limit cancels, then `reload` works. An answer in the same step as the limit counts.
- [ ] `edit` during a request cancels it and starts again. Without a request it starts none, and without a value it does nothing. With an edit before each answer, no answer replaces an edit.
- [ ] `retry` waits as the function says, stops with `None`, and never runs without `retry`. `reload` during the wait starts now.
- [ ] The end of the scope runs `on_cancel`, drops the future and writes nothing.
- [ ] `render` of an island with a load calls no function, and its HTML is the one of the loading state. In Chromium, the hydration keeps the nodes, also when `on:mount` sets the key, and `abort_signal()` is aborted at a cancel.
- [ ] A reader of two signals of the state never sees a mix.

### 5. `write` and `write_each`

- [ ] `send` runs one time for each `run` that gives `true`, also after a time limit, an error and one hour of time.
- [ ] `run` during a run gives `false`.
- [ ] `on_done` gets the input and the result, also for a time limit. It runs once for each result, can close its own slot, and does not run after the end of its scope or after `cancel`.
- [ ] The end of the scope does not cancel the call, and `cancel()` does.
- [ ] After a panic in the function, `run` works again. A load whose future panicked is `TimedOut` at its limit.
- [ ] `run` from its own function gives `false`. `run` from `on_done` works, and the state is that of the new run.
- [ ] `write_each`: two keys run together, and one key runs once at a time, also with another input. `running(&key)` gives the input of the key and is `None` after its result. An effect that reads it runs again.
- [ ] `write_each`: an item that leaves a `<For>` during its write does not stop it, and `on_done` in the island gets the failure with the input.
- [ ] Each criterion above for `write` holds for one key of `write_each` too, apart from the signals `value` and `error`. `cancel(&key)` stops only this key.
- [ ] After `cancel` and `cancel(&key)`: nothing runs, no value, no error, no `on_done`, and `run` works again.
- [ ] Two answers of `write_each` arrive in one step, and `on_done` panics for the first: the second still gets its own result, not a time limit.
- [ ] A `compile_fail` example for each shows that `Write` and `WriteEach` have no `retry`.
- [ ] The sketch in `crates/weave-reactive/tests/loading_design` is gone. Each of its tests exists in 1, 2, 4 or here.

### 6. `http::Request`, and the abort of a `#[server]` call

- [ ] In Chromium against a test server: the four methods, a JSON body, headers of the app, the base path, an empty answer.
- [ ] An error keeps the status, the body and `Retry-After` in seconds and as a date. A lost connection is `Network`, and a body that is not JSON is `Decode`.
- [ ] Another key and a time limit abort the request: the test sees the cancelled request on the network. `weave-browser-test` can hold a request of each method.
- [ ] A `#[server]` call whose future is dropped is aborted.

### 7. The desktop host and `Harness::advance`

- [ ] A timeout and an answer from a thread change the view with no input, in `Harness`, without real time.
- [ ] The real host, with real timers of some milliseconds: it wakes the app, never before the due time, and not again when no timer is left. The test has no upper limit for the time, only one against a hang.
- [ ] A timer that is removed, or an earlier one that is added, changes the next wake.
- [ ] `after_change` and `title_from` run after a timer. The end of the app drops the timers and the running writes, and ends the thread.
- [ ] A panic in `on_done` or in a function of `on_cancel` comes out of the wake or the action, and the view still shows the new state.
- [ ] Two harnesses in one thread, each made with its own `TestClock`: `advance` of one does not run the timers of the other.

### 8. An example and the guide

- [ ] A page of an example has a list, a selected item, a dialog with a write, and a notice that pauses, with a small API of its own that the test can hold.
- [ ] Native tests use `TestClock` and `Calls`. A browser test holds the answer of the first item, selects the second, and never sees the first.
- [ ] The list has a filter, and two items can be written at the same time. A browser test holds a write, filters its item away, lets the write fail, and sees a message that names the item.
- [ ] The example has two accounts, in a slot as in decision 58. A test signs out, and then changes the account, during a load and a write: the load is cancelled, the server gets the write one time with the login of the first account, and the second account sees no message and no data of it. Another test signs out from `on_done` after a 401, with a memo and an effect that read the old write: nothing panics.
- [ ] The README explains the API, the children of `<Show>`, the sign-out, and what a write does at the end of its scope, with the example of the new API key and what the app must do for it. "Not in the MVP" no longer lists the loading of data in islands.

### 9. Later: `new_version` on the driver

- [ ] The browser tests of [ADR 0026](0026-new-version-signal.md) pass without a weaker check, apart from the clock that they replace.
- [ ] A native test runs the whole watcher with `TestClock` and `Calls`.
- [ ] The size of the `.wasm` file of an app that uses only `new_version` is in the pull request. If it grows by more than the browser code that goes away, the issue is closed without a change.

## Decisions of the maintainer

On 2026-12-21:

1. **A write goes on when its scope ends, and nobody is told** (decision 26).
2. **The core is a new crate, `weave-async`** (decision 1).
3. **The default time limits are 30 seconds for a load and 60 seconds for a write** (decision 31).
4. **Weave has `weave::http::Request`** (decision 53).
5. **A first value from the props comes later** (see "Left out"). Ember does not need it now.

Ember then read the draft against its own code. From that come `write_each` and the input in `on_done` (decisions 23 and 25), the timer in its own function (decision 35), the example of a new API key (decision 26) and the sign-out (decision 58).
