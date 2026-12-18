use surface::{Insets, Length, Node, Rect, Role, Style};
use surface_app::View;
use weave_desktop::{WeaveApp, action, testing::Harness};
use weave_surface::desktop::{
    Density, DesktopMenuItem, DesktopTheme, LayoutDirection, MenuController, MenuEntry,
    menu_separator,
};

fn entries(ids: &[String]) -> Vec<MenuEntry<'_>> {
    let mut rows = ids
        .iter()
        .map(|id| DesktopMenuItem::new(id, "Item", action(|| {})).into_entry())
        .collect::<Vec<_>>();
    if rows.len() > 1 {
        rows.insert(1, menu_separator("sep"));
    }
    rows
}

fn compare(
    w: f32,
    h: f32,
    trigger: Rect,
    direction: LayoutDirection,
    density: Density,
    count: usize,
) {
    let (app, expected) = WeaveApp::with_state(
        || {},
        move |_| {
            let menu = MenuController::new();
            menu.set_anchor_rect(trigger, Rect::new(0., 0., w, h));
            menu.open();
            let theme = DesktopTheme::dark(density);
            let ids = (0..count)
                .map(|i| format!("action-{i}"))
                .collect::<Vec<_>>();
            let layout = menu
                .resolve_layout(&theme, 220., &entries(&ids), direction)
                .unwrap();
            (layout.bounds, move || {
                let style = Style::column()
                    .width(Length::Px(trigger.width))
                    .height(Length::Px(trigger.height))
                    .fixed(Insets {
                        left: Length::Px(trigger.x),
                        top: Length::Px(trigger.y),
                        ..Default::default()
                    });
                let button = View::new(Node::new(Role::Button, "Open").id("trigger").styled(style))
                    .on_press(action(|| {}));
                let overlay = menu
                    .render_with_direction(
                        &theme,
                        "m",
                        "Menu",
                        "trigger",
                        220.,
                        direction,
                        entries(&ids),
                    )
                    .unwrap();
                View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                    .children([button, overlay])
            })
        },
    );
    let harness = Harness::open(w, h, |_| app);
    let bounds = |id| harness.runtime().node_geometry(id).unwrap().bounds;
    assert_eq!(bounds("trigger"), trigger);
    let actual = bounds("m");
    assert_eq!(
        actual, expected,
        "{w}x{h}, {trigger:?} {direction:?} {density:?}, {count} items"
    );
    if (w, h, count, trigger.x, direction) == (320., 240., 12, 10., LayoutDirection::LeftToRight) {
        // The full trigger leaves no room on either side. The menu must scroll below it.
        assert_eq!(actual, Rect::new(10., 39., 220., 193.));
    }
}

#[test]
fn anchored_prediction_matches_rendered_bounds() {
    for (w, h) in [(600., 400.), (320., 240.), (220., 150.)] {
        for direction in [LayoutDirection::LeftToRight, LayoutDirection::RightToLeft] {
            for density in [Density::Standard, Density::Compact, Density::Dense] {
                for count in [1, 3, 12] {
                    for (x, y) in [(10., 5.), (w / 2., h / 2.), (w - 100., h - 40.)] {
                        compare(w, h, Rect::new(x, y, 90., 30.), direction, density, count);
                    }
                }
            }
        }
    }
}
