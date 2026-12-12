//! Merged notices.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use surface_app::Runtime;
use weave_desktop::{Notifier, WeaveApp};
use weave_reactive::signal;

use crate::{Count, label, shown, window};

#[test]
fn many_notices_before_a_wake_run_the_receiver_once() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let mut notifier = None;
    let app = WeaveApp::new(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            let (runs, set_runs) = signal(0);
            notifier = Some(cx.notifier(move || set_runs.update(|n| *n += 1)));
            move || window([label(runs.get().to_string())])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    let notifier: Notifier = notifier.expect("setup ran");

    runtime.wake().unwrap();
    assert_eq!(shown(&runtime), "0", "a wake with no notice runs nothing");

    thread::spawn(move || (0..3).for_each(|_| assert!(notifier.notify())))
        .join()
        .unwrap();
    assert!(wakes.load(Ordering::SeqCst) > 0);
    runtime.wake().unwrap();
    assert_eq!(shown(&runtime), "1");

    runtime.wake().unwrap();
    assert_eq!(shown(&runtime), "1", "the notices are used up");
}

#[test]
fn a_notice_during_the_receiver_needs_one_more_wake() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let runs = Count::default();
    let ran = runs.clone();
    let mut notifier = None;
    let app = WeaveApp::new(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            let (made, notices) = cx.merged_channel();
            let again = made.clone();
            cx.receive(notices, move |()| {
                ran.add();
                if ran.get() == 1 {
                    let again = again.clone();
                    thread::spawn(move || assert!(again.notify()))
                        .join()
                        .unwrap();
                }
            });
            notifier = Some(made);
            || window([])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    notifier.expect("setup ran").notify();
    runtime.wake().unwrap();
    assert_eq!(runs.get(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "it asked for a wake");

    runtime.wake().unwrap();
    assert_eq!(runs.get(), 2);
}

#[test]
fn a_late_notice_is_dropped() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let mut notifier = None;
    let app = WeaveApp::new(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            notifier = Some(cx.notifier(|| {}));
            || window([])
        },
    );
    let runtime = Runtime::new(app).unwrap();
    drop(runtime);

    let notifier = notifier.expect("setup ran");
    let sent = thread::spawn(move || notifier.notify()).join().unwrap();

    assert!(!sent);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
}
