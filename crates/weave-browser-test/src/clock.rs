//! A clock of a page that the test moves (ADR 0028, decision 41).

/// A script for [`Page::run_before_load`](crate::Page::run_before_load). Time
/// passes only when the test says so, for `performance.now`, `Date.now` and
/// each `setTimeout` with a delay. A `setTimeout` without a delay, or with a
/// delay of zero, is the real one: it only waits for a turn of the browser. So
/// is one of exactly 1000000007 milliseconds, the script limit of the driver of
/// Safari: Safari sets it with the `setTimeout` of the page.
/// `visibilityState` is the real one until the test sets it.
///
/// The page has the object `__clock`:
///
/// - `advance(ms)` moves the time and runs the timers that are due in it, by
///   due time and then by age.
/// - `sleep(ms)` moves the time and runs no timer, as while a computer sleeps.
/// - `delays()` gives the delay of each timer that waits, the oldest first.
/// - `timers()` gives the number of them.
/// - `visibility(state)` sets `visibilityState` and fires `visibilitychange`.
pub const CLOCK: &str = r"(() => {
    const start = Date.now();
    const origin = Math.floor(performance.now());
    let passed = 0;
    Date.now = () => start + passed;
    Object.defineProperty(performance, 'now', { configurable: true, value: () => origin + passed });
    const timers = new Map();
    let id = 1e9;
    const later = window.setTimeout.bind(window);
    const cancel = window.clearTimeout.bind(window);
    window.setTimeout = (run, delay, ...rest) => {
        if (!(delay > 0) || delay === 1000000007) return later(run, delay, ...rest);
        timers.set(++id, { at: passed + Number(delay), delay: Number(delay), run, rest });
        return id;
    };
    window.clearTimeout = (which) => { if (!timers.delete(which)) cancel(which); };
    const real = Object.getOwnPropertyDescriptor(Document.prototype, 'visibilityState');
    let shown = null;
    Object.defineProperty(Document.prototype, 'visibilityState', {
        configurable: true,
        get() { return shown ?? real.get.call(this); },
    });
    window.__clock = {
        advance(ms) {
            const end = passed + ms;
            for (;;) {
                const due = [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
                if (!due) break;
                timers.delete(due[0]);
                // After a sleep a timer is late: the time does not go back.
                passed = Math.max(passed, due[1].at);
                due[1].run(...due[1].rest);
            }
            passed = end;
        },
        sleep(ms) { passed += ms; },
        visibility(value) { shown = value; document.dispatchEvent(new Event('visibilitychange')); },
        delays() { return [...timers.values()].map((t) => t.delay); },
        timers() { return timers.size; },
    };
})();";
