use std::cell::Cell;
use std::rc::Rc;

use surface::{Color, ExtendedPaintOp, Length, Node, PaintTransform, Rect, Role, Style};
use surface_app::View;
use weave_desktop::{WeaveApp, action, testing::Harness};
use weave_reactive::{on_cleanup, signal};

#[test]
fn restoring_the_same_state_restores_the_display_list() {
    let (app, set_active) = WeaveApp::with_state(
        || {},
        |_| {
            let (active, set_active) = signal(false);
            (set_active, move || {
                let color = if active.get() {
                    Color::rgb(5, 123, 86)
                } else {
                    Color::rgb(22, 85, 168)
                };
                View::new(Node::new(Role::Window, "Page").styled(Style::column().background(color)))
            })
        },
    );
    let mut harness = Harness::open(160., 120., |_| app);
    let initial = harness.frame().clone();
    for active in [true, false] {
        harness
            .runtime_mut()
            .apply(action(move || set_active.set(active)))
            .unwrap();
        harness.draw();
        if active {
            assert_ne!(harness.frame(), &initial);
        } else {
            assert_eq!(harness.frame(), &initial);
        }
    }
}

#[test]
fn tracking_a_view_scope_preserves_root_and_nested_modal_transforms() {
    let transform = PaintTransform {
        source: Rect::new(0., 0., 80., 60.),
        destination: Rect::new(20., 15., 80., 60.),
        clip: Rect::new(0., 0., 160., 120.),
        radius: 2.,
        opacity: 0.75,
    };
    for nested in [false, true] {
        let cleaned = Rc::new(Cell::new(0));
        let counter = cleaned.clone();
        let mut harness = Harness::open(160., 120., move |wake| {
            WeaveApp::new(
                move || wake.wake(),
                move |_| {
                    move || {
                        let counter = counter.clone();
                        on_cleanup(move || counter.set(counter.get() + 1));
                        let style = Style::column()
                            .width(Length::Px(80.))
                            .height(Length::Px(60.))
                            .background(Color::rgb(225, 25, 45));
                        let panel = View::new(
                            Node::new(Role::Dialog, "Settings")
                                .id("dialog")
                                .styled(style),
                        )
                        .modal_overlay(action(|| {}))
                        .paint_modal_panel_transform(move || Some(transform));
                        if nested {
                            super::window([panel])
                        } else {
                            panel
                        }
                    }
                },
            )
        });
        for frame in 0..3 {
            if frame != 0 {
                harness.runtime_mut().wake().unwrap();
                harness.draw();
            }
            let transforms = harness
                .frame()
                .ops()
                .iter()
                .filter_map(|op| match op {
                    ExtendedPaintOp::BeginTransformGroup { transform } => Some(*transform),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(transforms, [transform], "nested={nested}, frame={frame}");
        }
        assert_eq!(cleaned.get(), 1);
        drop(harness);
        assert_eq!(cleaned.get(), 3);
    }
}
