//! A modifier key changes while the pointer stays still. The node that asks
//! for them (`View::on_modifiers_change`) returns an `Action`, the `Action`
//! changes the state, and the view shows the new state (Surface v0.1.139).

use surface::{Length, Node, Role, Style};
use surface_app::{Event, Modifiers, View};
use weave_desktop::testing::{Harness, TestWake};
use weave_desktop::{WeaveApp, action};
use weave_reactive::signal;

use crate::{label, shown, window};

/// A panel of 200 by 100 at the top left. It shows the keys held over it.
fn panel(wake: TestWake) -> WeaveApp {
    WeaveApp::new(
        move || wake.wake(),
        |_cx| {
            let (held, set_held) = signal(Modifiers::default());
            move || {
                let panel = View::new(
                    Node::new(Role::Group, "Panel").id("panel").styled(
                        Style::column()
                            .width(Length::Px(200.))
                            .height(Length::Px(100.)),
                    ),
                )
                .on_modifiers_change(move |input| {
                    Some(action(move || set_held.set(input.modifiers)))
                })
                .children([label(describe(held.get()))]);
                window([panel])
            }
        },
    )
}

/// The held keys as text: `none`, or the names joined with `+`.
fn describe(keys: Modifiers) -> String {
    if keys.is_empty() {
        return "none".to_owned();
    }
    let mut names = Vec::new();
    if keys.shift {
        names.push("shift");
    }
    if keys.control {
        names.push("control");
    }
    if keys.alt {
        names.push("alt");
    }
    if keys.meta {
        names.push("meta");
    }
    names.join("+")
}

#[test]
fn a_modifier_change_without_pointer_movement_updates_the_view() {
    let mut harness = Harness::open(400.0, 300.0, panel);
    // One move puts the pointer over the panel. The changes below do not move it.
    harness
        .runtime_mut()
        .dispatch(Event::PointerMove { x: 150.0, y: 80.0 })
        .unwrap();
    harness.draw();
    assert_eq!(shown(harness.runtime()), "none");

    let meta = Modifiers {
        meta: true,
        ..Modifiers::default()
    };
    assert!(harness.runtime_mut().dispatch_modifiers(meta).unwrap());
    harness.draw();
    assert_eq!(shown(harness.runtime()), "meta");

    // A shift added to the meta key is a new change, and the view follows it.
    let meta_shift = Modifiers {
        shift: true,
        ..meta
    };
    assert!(
        harness
            .runtime_mut()
            .dispatch_modifiers(meta_shift)
            .unwrap()
    );
    harness.draw();
    assert_eq!(shown(harness.runtime()), "shift+meta");

    // Releasing every key is a change too: the panel learns that none is held.
    assert!(
        harness
            .runtime_mut()
            .dispatch_modifiers(Modifiers::default())
            .unwrap()
    );
    harness.draw();
    assert_eq!(shown(harness.runtime()), "none");
}
