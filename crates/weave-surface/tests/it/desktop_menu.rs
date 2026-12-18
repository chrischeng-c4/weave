use surface::{Node, Rect, Role, Style};
use surface_app::{Event, Key, KeyPress, Modifiers, View};
use weave_desktop::{WeaveApp, action, testing::Harness};
use weave_reactive::{scope, signal};
use weave_surface::desktop::{
    CommandMenuEntry, ContextMenuState, Density, DesktopMenuItem, DesktopTheme, LayoutDirection,
    MaterialSymbol, MenuController, MenuPlacement, MenuTypeahead, MenuTypeaheadItem,
    TYPEAHEAD_TIMEOUT_MS, menu_separator,
};

fn bounds_of(harness: &Harness, id: &str) -> Rect {
    let node_id = harness
        .runtime()
        .dom()
        .by_id(id)
        .unwrap_or_else(|| panic!("missing node id `{id}`"));
    harness.runtime().computed().expect("layout computed").nodes[node_id.index()].bounds
}

fn char_key(ch: &str) -> KeyPress {
    KeyPress::new(Key::Character(ch.into()), Modifiers::default())
}

#[test]
fn context_menu_flips_near_bottom_right_and_dismisses_on_escape() {
    let (mut harness, (menu_state, triggered)) = {
        let mut handles = None;
        let harness = Harness::open(600., 400., |wake| {
            let (app, st) = WeaveApp::with_state(
                move || wake.wake(),
                |_| {
                    let menu = ContextMenuState::new();
                    menu.set_viewport(600., 400.);
                    menu.open_at_with_focus((585., 390.), "trigger-btn");
                    let (triggered, set_triggered) = signal(None::<&'static str>);
                    let theme = DesktopTheme::dark(Density::Compact);
                    let view = move || {
                        let trigger = theme.button("trigger-btn", "Open", action(|| {}));
                        let mut children = vec![trigger];
                        if let Some(overlay) = menu.render(
                            &theme,
                            "tab-context-menu",
                            "Tab actions",
                            [
                                DesktopMenuItem::new(
                                    "tab-menu-pin",
                                    "Pin tab",
                                    action(move || set_triggered.set(Some("pin"))),
                                )
                                .leading_symbol(MaterialSymbol::Bookmark)
                                .checked(true)
                                .into_entry(),
                                DesktopMenuItem::new(
                                    "tab-menu-move-left",
                                    "Move left",
                                    action(move || set_triggered.set(Some("left"))),
                                )
                                .disabled(true)
                                .into_entry(),
                                menu_separator("tab-menu-sep"),
                                DesktopMenuItem::new(
                                    "tab-menu-close",
                                    "Close tab",
                                    action(move || set_triggered.set(Some("close"))),
                                )
                                .leading_symbol(MaterialSymbol::Close)
                                .into_entry(),
                            ],
                        ) {
                            children.push(overlay);
                        }
                        View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                            .children(children)
                    };
                    ((menu, triggered), view)
                },
            );
            handles = Some(st);
            app
        });
        (harness, handles.expect("handles"))
    };

    harness.draw();
    let bounds = bounds_of(&harness, "tab-context-menu");
    assert!(
        bounds.x + bounds.width <= 600. - 8. + 0.5,
        "menu must flip left inside right viewport inset: {bounds:?}"
    );
    assert!(
        bounds.y + bounds.height <= 400. - 8. + 0.5,
        "menu must flip above bottom viewport inset: {bounds:?}"
    );
    assert!(
        bounds.y < 390. - bounds.height + 1.,
        "expected flip above click y=390: {bounds:?}"
    );

    harness
        .runtime_mut()
        .key(&char_key("c"))
        .expect("typeahead key c");
    assert_eq!(harness.runtime().focused(), Some("tab-menu-close"));
    assert_eq!(
        menu_state.last_typeahead_target().as_deref(),
        Some("tab-menu-close")
    );

    harness
        .runtime_mut()
        .activate("tab-menu-close")
        .expect("activate close");
    assert_eq!(triggered.get(), Some("close"));

    harness
        .runtime_mut()
        .dispatch(Event::Cancel)
        .expect("escape cancel");
    assert!(!menu_state.is_open());
    assert!(harness.runtime().dom().by_id("tab-context-menu").is_none());
    assert_eq!(harness.runtime().focused(), Some("trigger-btn"));
}

#[test]
fn context_menu_live_multichar_typeahead_survives_rebuilds_and_resets_after_500ms() {
    let (mut harness, menu_state) = {
        let mut handle = None;
        let harness = Harness::open(600., 400., |wake| {
            let (app, menu) = WeaveApp::with_state(
                move || wake.wake(),
                |_| {
                    let menu = ContextMenuState::new();
                    menu.set_viewport(600., 400.);
                    menu.open_at((120., 120.));
                    let theme = DesktopTheme::dark(Density::Compact);
                    let view = move || {
                        let mut children = Vec::new();
                        if let Some(overlay) = menu.render(
                            &theme,
                            "live-typeahead-ctx",
                            "Item actions",
                            [
                                DesktopMenuItem::new("open", "Open", action(|| {})).into_entry(),
                                DesktopMenuItem::new("dup", "Duplicate", action(|| {}))
                                    .into_entry(),
                                DesktopMenuItem::new("del", "Delete", action(|| {})).into_entry(),
                                DesktopMenuItem::new("edit", "Edit", action(|| {})).into_entry(),
                            ],
                        ) {
                            children.push(overlay);
                        }
                        View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                            .children(children)
                    };
                    (menu, view)
                },
            );
            handle = Some(menu);
            app
        });
        (harness, handle.expect("menu state"))
    };

    harness.draw();
    assert_eq!(harness.runtime().focused(), Some("open"));

    // Typing "d" then "e" within 500ms builds prefix "de" -> lands on "del" (Delete), NOT "edit"!
    harness.runtime_mut().set_time(100.0);
    harness.runtime_mut().key(&char_key("d")).expect("key d");
    assert_eq!(harness.runtime().focused(), Some("dup"));
    assert_eq!(menu_state.last_typeahead_target().as_deref(), Some("dup"));

    harness.runtime_mut().set_time(250.0);
    harness.runtime_mut().key(&char_key("e")).expect("key e");
    assert_eq!(
        harness.runtime().focused(),
        Some("del"),
        "H4: live multi-char 'de' must match Delete, not single-char Edit"
    );
    assert_eq!(menu_state.last_typeahead_target().as_deref(), Some("del"));

    harness.runtime_mut().set_time(400.0);
    harness.runtime_mut().key(&char_key("l")).expect("key l");
    assert_eq!(harness.runtime().focused(), Some("del"));

    // After > 500ms inactivity, buffer resets so typing "e" jumps to "edit".
    harness.runtime_mut().set_time(1000.0);
    harness
        .runtime_mut()
        .key(&char_key("e"))
        .expect("key e after timeout");
    assert_eq!(
        harness.runtime().focused(),
        Some("edit"),
        "H4: after >500ms inactivity buffer must reset so 'e' matches Edit"
    );
    assert_eq!(menu_state.last_typeahead_target().as_deref(), Some("edit"));
}

#[test]
fn anchored_menu_controller_clamps_tall_menu_scales_density_and_supports_live_typeahead() {
    let (mut harness, controller) = {
        let mut handle = None;
        let harness = Harness::open(600., 300., |wake| {
            let (app, ctrl) = WeaveApp::with_state(
                move || wake.wake(),
                |_| {
                    let ctrl = MenuController::new();
                    ctrl.set_anchor_rect(
                        Rect::new(40., 250., 120., 32.),
                        Rect::new(0., 0., 600., 300.),
                    );
                    ctrl.open();
                    let theme = DesktopTheme::dark(Density::Compact);
                    let view = move || {
                        let trigger = theme.button("anchor-trigger", "Actions", action(|| {}));
                        let mut entries = vec![
                            DesktopMenuItem::new("dup", "Duplicate", action(|| {})).into_entry(),
                            DesktopMenuItem::new("del", "Delete", action(|| {})).into_entry(),
                            DesktopMenuItem::new("edit", "Edit", action(|| {})).into_entry(),
                            menu_separator("sep-0"),
                        ];
                        let extra: Vec<String> = (0..18).map(|i| format!("extra-{i}")).collect();
                        let extra_labels: Vec<String> =
                            (0..18).map(|i| format!("Extra action {i}")).collect();
                        for (id, label) in extra.iter().zip(extra_labels.iter()) {
                            entries.push(
                                DesktopMenuItem::new(id.as_str(), label.as_str(), action(|| {}))
                                    .into_entry(),
                            );
                        }
                        let mut children = vec![trigger];
                        if let Some(overlay) = ctrl.render(
                            &theme,
                            "tall-anchored-menu",
                            "Tall menu",
                            "anchor-trigger",
                            220.,
                            entries,
                        ) {
                            children.push(overlay);
                        }
                        View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                            .children(children)
                    };
                    (ctrl, view)
                },
            );
            handle = Some(ctrl);
            app
        });
        (harness, handle.expect("controller"))
    };

    harness.draw();
    // M3: 21 items (~800px desired) inside 600x300 viewport must clamp inside safe inset.
    let bounds = bounds_of(&harness, "tall-anchored-menu");
    assert!(
        bounds.y >= 8.0 - 0.5 && bounds.y + bounds.height <= 300.0 - 8.0 + 0.5,
        "M3: tall anchored menu must clamp within viewport safe inset: {bounds:?}"
    );
    assert!(
        bounds.height <= 284.5,
        "M3: tall anchored menu height must clamp to <= 284dp so it scrolls: {bounds:?}"
    );

    // H4: live multi-char typeahead + >500ms reset on MenuController.
    harness.runtime_mut().set_time(100.0);
    harness.runtime_mut().key(&char_key("d")).expect("key d");
    harness.runtime_mut().set_time(250.0);
    harness.runtime_mut().key(&char_key("e")).expect("key e");
    assert_eq!(harness.runtime().focused(), Some("del"));
    assert_eq!(controller.last_typeahead_target().as_deref(), Some("del"));

    harness.runtime_mut().set_time(900.0);
    harness
        .runtime_mut()
        .key(&char_key("e"))
        .expect("key e after timeout");
    assert_eq!(harness.runtime().focused(), Some("edit"));
}

#[test]
fn menu_actions_clear_the_search_prefix_on_each_reopen() {
    let _scope = scope(|| {
        let menu = MenuController::new();
        let toggle = menu.toggle_action();
        let dismiss = menu.dismiss_action();
        for close in [toggle.clone(), dismiss] {
            toggle();
            assert!(menu.is_open());
            let state = menu.typeahead_state();
            assert!(state.borrow().buffer().is_empty());
            state.borrow_mut().push_char('a', 100, &[], None);
            assert_eq!(state.borrow().buffer(), "a");
            close();
            assert!(!menu.is_open());
            assert!(state.borrow().buffer().is_empty());
        }
    });
}

#[test]
fn menu_typeahead_struct_density_override_and_checked_icon_precedence() {
    let mut ta = MenuTypeahead::new();
    assert_eq!(ta.timeout_ms(), TYPEAHEAD_TIMEOUT_MS);
    let items = [
        MenuTypeaheadItem {
            id: "pin",
            label: "Pin tab",
            disabled: false,
        },
        MenuTypeaheadItem {
            id: "clear",
            label: "Clear history",
            disabled: true,
        },
        MenuTypeaheadItem {
            id: "close",
            label: "Close tab",
            disabled: false,
        },
        MenuTypeaheadItem {
            id: "copy",
            label: "Copy path",
            disabled: false,
        },
    ];
    assert_eq!(ta.push_char('c', 100, &items, Some("pin")), Some("close"));
    assert_eq!(ta.push_char('o', 350, &items, Some("close")), Some("copy"));
    assert_eq!(ta.push_char('p', 900, &items, Some("copy")), Some("pin"));

    // M3: MenuController respects per-menu density override in resolve_layout.
    let _scope = scope(|| {
        let controller = MenuController::new();
        controller.set_anchor_rect(
            Rect::new(420., 360., 120., 32.),
            Rect::new(0., 0., 600., 400.),
        );
        let standard_theme = DesktopTheme::dark(Density::Standard);
        let entries = [
            DesktopMenuItem::new("a", "Alpha", action(|| {})).into_entry(),
            DesktopMenuItem::new("b", "Beta", action(|| {})).into_entry(),
            DesktopMenuItem::new("c", "Gamma", action(|| {})).into_entry(),
        ];
        let std_layout = controller
            .resolve_layout(
                &standard_theme,
                200.,
                &entries,
                LayoutDirection::LeftToRight,
            )
            .expect("standard layout");
        assert_eq!(std_layout.placement, MenuPlacement::Above);
        assert!(std_layout.bounds.y + std_layout.bounds.height <= 360.);

        controller.set_density(Some(Density::Dense));
        let dense_layout = controller
            .resolve_layout(
                &standard_theme,
                200.,
                &entries,
                LayoutDirection::LeftToRight,
            )
            .expect("dense layout");
        assert!(
            dense_layout.bounds.height < std_layout.bounds.height,
            "M3: Dense override height ({}) must be smaller than Standard ({})",
            dense_layout.bounds.height,
            std_layout.bounds.height
        );
    });

    // L6: DesktopMenuItem::checked(false) clears check & checked(true) preserves explicit trailing icon.
    let cleared = DesktopMenuItem::new("i1", "Item", action(|| {}))
        .checked(true)
        .checked(false)
        .into_entry();
    let CommandMenuEntry::Item(i1) = cleared else {
        panic!("item")
    };
    assert!(i1.leading_icon.is_none() && i1.trailing_icon.is_none());

    let trailing_preserved = DesktopMenuItem::new("i2", "Item", action(|| {}))
        .trailing_symbol(MaterialSymbol::OpenInNew)
        .checked(true)
        .into_entry();
    let CommandMenuEntry::Item(i2) = trailing_preserved else {
        panic!("item")
    };
    assert!(
        i2.trailing_icon.is_some(),
        "explicit trailing icon preserved"
    );
    assert!(
        i2.leading_icon.is_some(),
        "check placed in free leading slot"
    );
}

#[test]
fn checked_items_preserve_both_explicit_icons() {
    let entry = DesktopMenuItem::new("pin", "Pin", action(|| {}))
        .leading_symbol(MaterialSymbol::Bookmark)
        .trailing_symbol(MaterialSymbol::OpenInNew)
        .checked(true)
        .into_entry();
    let CommandMenuEntry::Item(item) = entry else {
        panic!("expected a command")
    };
    assert_eq!(
        item.leading_icon.as_ref(),
        Some(MaterialSymbol::Bookmark.icon())
    );
    assert_eq!(
        item.trailing_icon.as_ref(),
        Some(MaterialSymbol::OpenInNew.icon())
    );
}

#[test]
fn context_menus_work_before_the_first_viewport_report() {
    for custom in [false, true] {
        let mut harness = Harness::open(600., 400., |wake| {
            WeaveApp::new(
                move || wake.wake(),
                move |_| {
                    let state = ContextMenuState::new();
                    state.open_at((30., 40.));
                    let theme = DesktopTheme::dark(Density::Compact);
                    move || {
                        let menu =
                            if custom {
                                state.render_custom(
                                    &theme,
                                    "sheet",
                                    "Actions",
                                    180.,
                                    [theme.button("copy", "Copy", action(|| {}))],
                                )
                            } else {
                                state.render(
                                    &theme,
                                    "sheet",
                                    "Actions",
                                    [DesktopMenuItem::new("copy", "Copy", action(|| {}))
                                        .into_entry()],
                                )
                            };
                        View::new(Node::new(Role::Window, "Test")).children(menu)
                    }
                },
            )
        });
        let bounds = bounds_of(&harness, "sheet");
        assert!(bounds.width > 0. && bounds.height > 0.);
        assert!(harness.runtime().dom().by_id("copy").is_some());
        let escape = surface_app::KeyStroke::new(Some(Key::Escape), Modifiers::default());
        let surface_app::KeyOutcome::Dispatch(event @ Event::Cancel) =
            harness.key_stroke(&escape, None)
        else {
            panic!("Escape should dispatch Cancel")
        };
        harness.runtime_mut().dispatch(event).unwrap();
        assert!(harness.runtime().dom().by_id("sheet").is_none());
    }
}

#[test]
fn anchored_menu_uses_keyboard_typeahead_after_its_trigger_is_measured() {
    use std::cell::Cell;
    use std::rc::Rc;
    use surface_app::AnimationFrame;
    use surface_material::{CommandMenuMeasurement, CommandMenuOptions};
    use weave_surface::desktop::{anchored_menu, menu_item};

    let measured = Rc::new(Cell::new(CommandMenuMeasurement::default()));
    let handle = measured.clone();
    let mut harness = Harness::open(600., 400., |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |_| {
                let theme = DesktopTheme::dark(Density::Standard);
                move || {
                    let menu = anchored_menu(
                        &theme,
                        CommandMenuOptions {
                            id: "commands",
                            label: "Actions",
                            trigger_id: "open",
                            open: true,
                            direction: LayoutDirection::LeftToRight,
                            preferred_width: 200.,
                            restore_focus_to: Some("open"),
                        },
                        theme.button("open", "Open", action(|| {})),
                        [
                            menu_item("copy", "Copy", action(|| {})),
                            menu_item("paste", "Paste", action(|| {})),
                        ],
                        action(|| {}),
                        &handle.get(),
                    );
                    View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                        .children([menu])
                }
            },
        )
    });
    assert!(harness.runtime().dom().by_id("paste").is_none());
    let mut measurement = measured.get();
    let frame = AnimationFrame {
        dom: harness.runtime().dom(),
        layout: harness.runtime().computed(),
        now_ms: Some(0.),
        reduced_motion: true,
    };
    assert!(measurement.advance("commands", "open", &frame).rebuild);
    measured.set(measurement);
    harness.runtime_mut().wake().unwrap();
    harness.draw();
    harness.runtime_mut().set_time(100.);
    harness.runtime_mut().key(&char_key("p")).unwrap();
    assert_eq!(harness.runtime().focused(), Some("paste"));
}

#[test]
fn anchored_menu_rebuilds_when_density_changes_and_restores_its_trigger() {
    let mut handle = None;
    let mut harness = Harness::open(640., 460., |wake| {
        let (app, menu) = WeaveApp::with_state(
            move || wake.wake(),
            |_| {
                let menu = MenuController::new();
                menu.set_anchor_rect(
                    Rect::new(10., 15., 120., 32.),
                    Rect::new(0., 0., 640., 460.),
                );
                let theme = DesktopTheme::dark(Density::Standard);
                let view = move || {
                    let trigger = theme.button("toggle", "Open", menu.toggle_action());
                    let overlay = menu.render(
                        &theme,
                        "commands",
                        "Commands",
                        "toggle",
                        220.,
                        [
                            DesktopMenuItem::new("copy", "Copy", action(|| {})).into_entry(),
                            DesktopMenuItem::new("paste", "Paste", action(|| {})).into_entry(),
                        ],
                    );
                    View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                        .children(std::iter::once(trigger).chain(overlay))
                };
                (menu, view)
            },
        );
        handle = Some(menu);
        app
    });
    let menu = handle.unwrap();
    assert!(harness.runtime().dom().by_id("commands").is_none());
    assert!(harness.runtime_mut().activate("toggle").unwrap());
    harness.draw();
    let standard = bounds_of(&harness, "commands");
    let focus = harness.runtime().focused().map(str::to_owned);
    assert!(focus.is_some());
    harness
        .runtime_mut()
        .apply(action(move || menu.set_density(Some(Density::Dense))))
        .unwrap();
    harness.draw();
    assert!(bounds_of(&harness, "commands").height < standard.height);
    assert_eq!(harness.runtime().focused(), focus.as_deref());
    harness
        .runtime_mut()
        .apply(action(move || menu.set_density(None)))
        .unwrap();
    harness.draw();
    assert_eq!(bounds_of(&harness, "commands"), standard);
    harness.runtime_mut().dispatch(Event::Cancel).unwrap();
    harness.draw();
    assert!(harness.runtime().dom().by_id("commands").is_none());
    assert_eq!(harness.runtime().focused(), Some("toggle"));
}
