//! Native desktop showcase using `weave_surface::desktop` MD3 Expressive
//! themes, Density (`0..-3`) switcher, Banner, anchored/context Menu, and DataTable.

use std::thread;
use std::time::Duration;

use surface::{Align, Length, Node, Role, Style};
use surface_app::{CloseDecision, Key, Modifiers, Shortcut, View};
use weave_desktop::{Action, WeaveApp, action};
use weave_reactive::signal;
use weave_surface::desktop::{
    BannerSeverity, BannerView, ButtonKind, ContextMenuState, Density, DesktopMenuItem,
    DesktopTheme, MaterialSymbol, MenuController, SegmentedChoice, SegmentedControl, material,
    menu_separator,
};

use crate::table::TableState;

// Outside macOS, `main` does not call this function. It is still compiled and tested.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn app(wake: impl Fn() + Send + Sync + 'static) -> WeaveApp {
    WeaveApp::new(wake, |cx| {
        cx.title("Weave desktop · MD3 Expressive");
        let (density, set_density) = signal(Density::Compact);
        let (clicks, set_clicks) = signal(0u32);
        let (working, set_working) = signal(false);
        let (sum, set_sum) = signal(None::<u64>);
        let (banner_dismissed, set_banner_dismissed) = signal(false);
        let (pinned, set_pinned) = signal(true);
        let (menu_note, set_menu_note) = signal("Right-click canvas or open Actions menu");

        let anchored_menu = MenuController::new();
        let context_menu = ContextMenuState::new();
        let table = TableState::new();

        cx.viewport_changed(move |w, h| {
            context_menu.set_viewport(w, h);
            context_menu.is_open()
        });
        cx.node_geometry_changed(["actions-menu-trigger"], move |_, geometry| {
            anchored_menu.update_from_geometry(geometry)
        });

        let done = cx.sender(move |value: u64| {
            set_sum.set(Some(value));
            set_working.set(false);
        });
        cx.shortcuts(move || {
            vec![Shortcut::new(
                Key::Character("a".into()),
                Modifiers::default(),
                action(move || set_clicks.update(|n| *n += 1)),
            )]
        });
        cx.close_requested(move || {
            if working.get() {
                CloseDecision::Cancel
            } else {
                CloseDecision::Allow
            }
        });

        move || {
            let active_density = density.get();
            let theme = DesktopTheme::light(active_density);
            let density_id = match active_density {
                Density::Standard => "density-0",
                Density::Comfortable => "density-1",
                Density::Compact => "density-2",
                Density::Dense => "density-3",
            };

            let density_switcher = SegmentedControl::new("density-segments", "Density scale")
                .width(340.)
                .choices([
                    SegmentedChoice::set_signal("density-0", "0", set_density, Density::Standard),
                    SegmentedChoice::set_signal(
                        "density-1",
                        "-1",
                        set_density,
                        Density::Comfortable,
                    ),
                    SegmentedChoice::set_signal("density-2", "-2", set_density, Density::Compact),
                    SegmentedChoice::set_signal("density-3", "-3", set_density, Density::Dense),
                ])
                .single(&theme, density_id)
                .unwrap_or_else(|| View::new(Node::new(Role::Group, "Density scale")));

            let count_btn = theme.button_with(
                "add",
                "按一下",
                ButtonKind::Filled,
                false,
                action(move || set_clicks.update(|n| *n += 1)),
            );
            let done_clone = done.clone();
            let start_btn = theme.button_with(
                "start",
                "開始背景工作",
                ButtonKind::Tonal,
                working.get(),
                action(move || {
                    set_working.set(true);
                    set_sum.set(None);
                    let done = done_clone.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_secs(1));
                        done.send((1..=10_000_000u64).sum());
                    });
                }),
            );
            let menu_btn = theme.button_with(
                "actions-menu-trigger",
                "Actions menu",
                ButtonKind::Outlined,
                false,
                anchored_menu.toggle_action(),
            );
            let context_btn = theme.button_with(
                "context-menu-trigger",
                "Context menu",
                ButtonKind::Text,
                false,
                action(move || {
                    let pos = context_menu
                        .viewport()
                        .map_or((240., 220.), |(w, h)| (w - 20., h - 20.));
                    context_menu.open_at_with_focus(pos, "context-menu-trigger");
                }),
            );

            let result = match sum.get() {
                Some(value) => format!("背景工作結果：{value}"),
                None if working.get() => "計算中……".to_owned(),
                None => "尚未開始背景工作".to_owned(),
            };
            let controls = View::new(
                Node::new(Role::Group, "Controls")
                    .styled(Style::row().gap(10.).align(Align::Center).wrap(true)),
            )
            .children([
                count_btn,
                start_btn,
                menu_btn,
                context_btn,
                text(&theme, "count", format!("點擊次數：{}", clicks.get())),
                text(&theme, "result", result),
            ]);

            let mut children = vec![
                View::new(
                    Node::new(Role::Group, "Header").styled(
                        Style::row()
                            .width(Length::Percent(1.))
                            .gap(12.)
                            .align(Align::Center)
                            .wrap(true),
                    ),
                )
                .children([
                    text(
                        &theme,
                        "density-label",
                        format!("Density ({})", active_density.as_str()),
                    ),
                    density_switcher,
                ]),
            ];

            if !banner_dismissed.get() {
                children.push(
                    BannerView::new("status-banner", menu_note.get())
                        .severity(BannerSeverity::Info)
                        .symbol(MaterialSymbol::Info)
                        .action(
                            "banner-reset",
                            "Reset clicks",
                            action(move || {
                                set_clicks.set(0);
                                set_menu_note.set("Click counter reset via MD3 Banner");
                            }),
                        )
                        .on_dismiss(action(move || set_banner_dismissed.set(true)))
                        .build(&theme),
                );
            }

            children.push(controls);
            children.push(table.view(&theme));

            let build_entries = |close: Action| {
                let is_pinned = pinned.get();
                let close_pin = close.clone();
                let close_banner = close.clone();
                [
                    DesktopMenuItem::new(
                        "menu-pin",
                        if is_pinned {
                            "Unpin workspace"
                        } else {
                            "Pin workspace"
                        },
                        action(move || {
                            set_pinned.set(!is_pinned);
                            set_menu_note.set("Toggled workspace pin via Menu");
                            close_pin();
                        }),
                    )
                    .leading_symbol(MaterialSymbol::Bookmark)
                    .checked(is_pinned)
                    .into_entry(),
                    DesktopMenuItem::new(
                        "menu-show-banner",
                        "Show notice banner",
                        action(move || {
                            set_banner_dismissed.set(false);
                            set_menu_note.set("Banner restored from Menu");
                            close_banner();
                        }),
                    )
                    .leading_symbol(MaterialSymbol::Info)
                    .into_entry(),
                    menu_separator("menu-sep"),
                    DesktopMenuItem::new("menu-disabled", "Archive (disabled)", action(|| {}))
                        .disabled(true)
                        .into_entry(),
                ]
            };

            if let Some(overlay) = anchored_menu.render(
                &theme,
                "actions-menu",
                "Workspace actions",
                "actions-menu-trigger",
                220.,
                build_entries(anchored_menu.dismiss_action()),
            ) {
                children.push(overlay);
            }
            if let Some(overlay) = context_menu.render(
                &theme,
                "context-menu",
                "Context actions",
                build_entries(context_menu.dismiss_action()),
            ) {
                children.push(overlay);
            }

            View::new(
                Node::new(Role::Window, "Weave desktop").styled(
                    Style::column()
                        .width(Length::Percent(1.))
                        .height(Length::Percent(1.))
                        .padding(20.)
                        .gap(14.)
                        .background(theme.colors().surface),
                ),
            )
            .children(children)
            .on_context_menu(move |point| {
                action(move || {
                    context_menu.open_at((point.x, point.y));
                })
            })
        }
    })
}

fn text(theme: &DesktopTheme, id: &str, content: String) -> View<Action> {
    View::new(
        Node::new(Role::Text, content.clone())
            .id(id)
            .text(content)
            .styled(
                Style::column()
                    .with_text_style(material::typography::BODY_MEDIUM)
                    .foreground(theme.colors().on_surface),
            ),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use surface_app::{Event, Key, KeyPress, Modifiers, Runtime};
    use weave_desktop::testing::Harness;

    const PATIENCE: Duration = Duration::from_secs(60);

    fn open() -> Harness {
        Harness::open(820., 620., |wake| super::app(move || wake.wake()))
    }

    fn text(harness: &Harness, id: &str) -> String {
        let dom = harness.runtime().dom();
        let node = dom
            .by_id(id)
            .unwrap_or_else(|| panic!("no node with the id {id:?}"));
        dom.get(node)
            .expect("the node is in the DOM")
            .text_value()
            .expect("the node has a text")
            .to_owned()
    }

    #[test]
    fn the_window_does_not_close_while_the_background_work_runs() {
        let mut harness = open();
        harness.runtime_mut().activate("start").unwrap();
        assert!(!harness.runtime_mut().request_close().unwrap());
        harness.wait("result", PATIENCE, |harness| {
            text(harness, "result").ends_with("50000005000000")
        });
        assert!(harness.runtime_mut().request_close().unwrap());
    }

    #[test]
    fn the_a_key_counts_a_click() {
        let mut harness = open();
        let press = KeyPress::new(Key::Character("a".into()), Modifiers::default());
        assert!(harness.runtime_mut().shortcut(&press).unwrap());
        assert_eq!(text(&harness, "count"), "點擊次數：1");
    }

    #[test]
    fn first_view_has_counter_banner_density_and_table() {
        let runtime = Runtime::new(super::app(|| {})).expect("the first view builds");
        let dom = runtime.snapshot().dom;
        let node = |id: &str| {
            dom.nodes
                .iter()
                .find(|node| node.stable_id() == Some(id))
                .unwrap_or_else(|| panic!("no node with the id {id:?}"))
        };
        assert_eq!(node("count").text_value(), Some("點擊次數：0"));
        assert_eq!(node("result").text_value(), Some("尚未開始背景工作"));
        node("add");
        node("start");
        node("density-segments");
        node("status-banner");
        node("tasks-table");
    }

    #[test]
    fn density_switcher_banner_and_context_menu_work_interactively() {
        let mut harness = open();
        harness.runtime_mut().activate("density-3").unwrap();
        assert_eq!(text(&harness, "density-label"), "Density (-3)");

        harness
            .runtime_mut()
            .activate("status-banner-dismiss")
            .unwrap();
        assert!(harness.runtime().dom().by_id("status-banner").is_none());

        harness
            .runtime_mut()
            .activate("context-menu-trigger")
            .unwrap();
        assert!(harness.runtime().dom().by_id("context-menu").is_some());
        harness.runtime_mut().dispatch(Event::Cancel).unwrap();
        assert!(harness.runtime().dom().by_id("context-menu").is_none());
    }
}
