//! Single-slot conflating channels (`Setup::latest` and `LatestSender`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use surface_app::Runtime;
use weave_desktop::{LatestSender, WeaveApp};
use weave_reactive::signal;

use crate::{Count, label, shown, window};

#[test]
fn latest_conflates_multiple_sends_and_wakes_once() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let deliveries = Count::default();
    let delivered = deliveries.clone();
    let mut sender = None;
    let app = WeaveApp::new(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            let (value, set_value) = signal(0u32);
            sender = Some(cx.latest(move |next: u32| {
                delivered.add();
                set_value.set(next);
            }));
            move || window([label(value.get().to_string())])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    let sender: LatestSender<u32> = sender.expect("setup ran");

    thread::spawn(move || {
        for value in 1..=5 {
            assert!(sender.send(value));
        }
    })
    .join()
    .unwrap();

    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "overwriting an unread slot must wake the UI only once"
    );
    assert_eq!(shown(&runtime), "0", "nothing changes before wake");

    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "5");
    assert_eq!(deliveries.get(), 1);

    runtime.wake().unwrap();
    assert_eq!(deliveries.get(), 1, "slot is empty after delivery");
}

#[test]
fn latest_drops_overwritten_values_immediately() {
    struct DropCounter(Arc<AtomicUsize>);
    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let dropped = Arc::new(AtomicUsize::new(0));
    let mut sender = None;
    let app = WeaveApp::new(
        || {},
        |cx| {
            sender = Some(cx.latest(move |_item: DropCounter| {}));
            || window([])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    let sender = sender.expect("setup ran");

    assert!(sender.send(DropCounter(Arc::clone(&dropped))));
    assert_eq!(dropped.load(Ordering::SeqCst), 0);

    assert!(sender.send(DropCounter(Arc::clone(&dropped))));
    assert_eq!(
        dropped.load(Ordering::SeqCst),
        1,
        "overwritten unread value is dropped on send"
    );

    runtime.wake().unwrap();
    assert_eq!(dropped.load(Ordering::SeqCst), 2);
}

#[test]
fn latest_send_during_receive_triggers_next_wake() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let runs = Count::default();
    let ran = runs.clone();
    let mut sender = None;
    let app = WeaveApp::new(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            let (made, inbox) = cx.latest_channel::<u32>();
            let (value, set_value) = signal(0u32);
            let again = made.clone();
            cx.receive(inbox, move |next| {
                ran.add();
                set_value.set(next);
                if next == 1 {
                    let again = again.clone();
                    thread::spawn(move || assert!(again.send(2)))
                        .join()
                        .unwrap();
                }
            });
            sender = Some(made);
            move || window([label(value.get().to_string())])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    assert!(sender.expect("setup ran").send(1));
    runtime.wake().unwrap();
    assert_eq!(shown(&runtime), "1");
    assert_eq!(runs.get(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 2);

    runtime.wake().unwrap();
    assert_eq!(shown(&runtime), "2");
    assert_eq!(runs.get(), 2);
}

#[test]
fn latest_after_drop_or_dropped_inbox_returns_false_without_waking() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let mut sender = None;
    let (app, unattached) = WeaveApp::with_state(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            sender = Some(cx.latest(|_: u32| {}));
            let (orphan, _dropped_inbox) = cx.latest_channel::<u32>();
            (orphan, || window([]))
        },
    );
    assert!(!unattached.send(1));
    assert_eq!(wakes.load(Ordering::SeqCst), 0);

    let runtime = Runtime::new(app).unwrap();
    drop(runtime);

    let sender = sender.expect("setup ran");
    let sent = thread::spawn(move || sender.send(7)).join().unwrap();
    assert!(!sent);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
}
