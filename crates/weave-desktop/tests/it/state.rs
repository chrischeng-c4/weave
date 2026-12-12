//! Values that leave `setup`, and receivers that come after them.

use std::rc::Rc;

use surface_app::Runtime;
use weave_desktop::{Sender, WeaveApp, action};
use weave_reactive::{ReadSignal, WriteSignal, signal};

use crate::{label, shown, window};

/// The state holds its sender, and the receiver needs the state.
struct Folder {
    name: ReadSignal<String>,
    set_name: WriteSignal<String>,
    found: Sender<String>,
}

#[test]
fn a_value_leaves_setup_and_its_receiver_comes_after_it() {
    let (app, folder) = WeaveApp::with_state(
        || {},
        |cx| {
            let (found, inbox) = cx.channel();
            let (name, set_name) = signal(String::from("none"));
            // A value that is sent before the receiver is there waits.
            assert!(found.send("early".to_owned()));
            let folder = Rc::new(Folder {
                name,
                set_name,
                found,
            });
            let receiver = folder.clone();
            cx.receive(inbox, move |next: String| receiver.set_name.set(next));
            let shown = folder.clone();
            (folder, move || window([label(shown.name.get())]))
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(shown(&runtime), "none");
    runtime.wake().unwrap();
    assert_eq!(shown(&runtime), "early");

    let set_name = folder.set_name;
    runtime
        .apply(action(move || set_name.set("menu".to_owned())))
        .unwrap();
    assert_eq!(shown(&runtime), "menu");

    drop(runtime);
    assert!(!folder.found.send("late".to_owned()));
    assert_eq!(Rc::strong_count(&folder), 1, "the app kept no clone");
}

#[test]
fn a_dropped_inbox_closes_its_channel() {
    let (_app, (sender, notifier)) = WeaveApp::with_state(
        || {},
        |cx| {
            let (sender, _) = cx.channel::<u32>();
            let (notifier, _) = cx.merged_channel();
            ((sender, notifier), || window([]))
        },
    );

    assert!(!sender.send(1));
    assert!(!notifier.notify());
}
