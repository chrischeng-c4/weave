//! A clock of a page that the test moves.

/// Time passes only when the test says so, for `Date.now` and for timers of
/// one second or more. `visibilityState` is the real one until the test sets it.
pub const CLOCK: &str = r"(() => {
    let now = Date.now();
    Date.now = () => now;
    const timers = new Map();
    let id = 1e9;
    const later = window.setTimeout.bind(window);
    const cancel = window.clearTimeout.bind(window);
    window.setTimeout = (run, delay, ...rest) => {
        if (!(delay >= 1000)) return later(run, delay, ...rest);
        timers.set(++id, { at: now + delay, delay, run });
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
            const end = now + ms;
            for (;;) {
                const due = [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
                if (!due) break;
                timers.delete(due[0]);
                now = due[1].at;
                due[1].run();
            }
            now = end;
        },
        // Time passes while the page sleeps: no timer runs.
        sleep(ms) { now += ms; },
        visibility(value) { shown = value; document.dispatchEvent(new Event('visibilitychange')); },
        // Without the time limit of a question, which is 10 seconds.
        timers() { return [...timers.values()].filter((t) => t.delay !== 10000).length; },
    };
})();";
