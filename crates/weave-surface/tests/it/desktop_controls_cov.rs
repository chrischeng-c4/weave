use std::time::Duration;

use surface::{Node, Rect, Role, Style};
use surface_app::{Key, KeyPress, Modifiers, View};
use surface_material::{SnackbarId, shape::LayoutDirection};
use weave_desktop::{WeaveApp, action, testing::Harness};
use weave_reactive::{scope, signal};
use weave_surface::desktop::{
    Density, DesktopTheme, MaterialSymbol, SearchKeyOutcome, SearchState, SegmentedChoice,
    SegmentedControl, SnackbarDuration, SnackbarQueue, SnackbarTicket, TooltipInput, TooltipSide,
    TooltipState, segmented_control,
};

fn key(k: Key) -> KeyPress {
    KeyPress {
        key: k,
        modifiers: Modifiers::default(),
        repeat: false,
    }
}

#[test]
fn modified_navigation_keys_leave_the_search_selection_alone() {
    let _scope = scope(|| {
        let search = SearchState::new();
        search.open();
        search.set_selected(Some(1));
        for modifiers in [
            Modifiers {
                shift: true,
                ..Default::default()
            },
            Modifiers {
                alt: true,
                ..Default::default()
            },
            Modifiers {
                meta: true,
                ..Default::default()
            },
        ] {
            for key in [Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End] {
                let press = KeyPress::new(key, modifiers);
                assert_eq!(search.handle_key(&press, 3), SearchKeyOutcome::Ignored);
                assert_eq!(search.selected(), Some(1));
                assert!(search.is_open());
            }
        }
    });
}

#[test]
fn search_segmented_snackbar_and_tooltip_edge_cases() {
    let _scope = scope(|| {
        let search = SearchState::default();
        assert!(!search.is_open());
        search.open();
        assert!(search.is_open());
        assert_eq!(search.selected_clamped(0), None);
        assert_eq!(search.down(0), None);
        assert_eq!(search.up(0), None);
        assert_eq!(search.first(0), None);
        assert_eq!(search.last(0), None);

        search.set_selected(Some(9));
        assert_eq!(search.selected_clamped(3), Some(2));
        assert_eq!(search.up(3), Some(1));
        assert_eq!(search.down(3), Some(2));
        assert_eq!(search.down(3), Some(0));
        assert_eq!(search.up(3), Some(2));
        search.reset();
        assert_eq!(search.selected(), None);
        assert_eq!(search.up(3), Some(2));
        assert_eq!(search.first(3), Some(0));
        assert_eq!(search.last(3), Some(2));

        let mut ctrl_press = key(Key::ArrowDown);
        ctrl_press.modifiers.control = true;
        assert_eq!(search.handle_key(&ctrl_press, 3), SearchKeyOutcome::Ignored);
        let mut shift_press = key(Key::Enter);
        shift_press.modifiers.shift = true;
        assert_eq!(
            search.handle_key(&shift_press, 3),
            SearchKeyOutcome::Ignored
        );
        assert_eq!(
            search.handle_key(&key(Key::Tab), 3),
            SearchKeyOutcome::Ignored
        );
        assert_eq!(
            search.handle_key(&key(Key::Home), 3),
            SearchKeyOutcome::Moved(Some(0))
        );
        assert_eq!(
            search.handle_key(&key(Key::End), 3),
            SearchKeyOutcome::Moved(Some(2))
        );
        assert_eq!(
            search.handle_key(&key(Key::ArrowDown), 3),
            SearchKeyOutcome::Moved(Some(0))
        );
        assert_eq!(
            search.handle_key(&key(Key::ArrowUp), 3),
            SearchKeyOutcome::Moved(Some(2))
        );
        assert_eq!(
            search.handle_key(&key(Key::Enter), 3),
            SearchKeyOutcome::Confirm(Some(2))
        );
        assert_eq!(
            search.handle_key(&key(Key::Escape), 3),
            SearchKeyOutcome::Dismissed
        );
        assert!(!search.is_open());

        search.set_query("  alp ");
        assert_eq!(search.query(), "  alp ");
        let items = ["Alpha", "Beta", "Alpine"];
        assert_eq!(search.filter_indices(&items, |s| s), vec![0, 2]);
        search.clear();
        assert_eq!(search.filter_indices(&items, |s| s), vec![0, 1, 2]);

        let theme = DesktopTheme::dark(Density::Compact);
        let (_sel_r, sel_w) = signal("a");
        let seg1 = SegmentedControl::new("seg-auto", "Mode")
            .direction(LayoutDirection::RightToLeft)
            .text_scale(1.1)
            .density(Density::Dense)
            .show_selected_icon(false)
            .single_line_labels(false)
            .choice(
                SegmentedChoice::set_signal("a", "A", sel_w, "a")
                    .with_icon(MaterialSymbol::Info.icon())
                    .with_name("Choice A")
                    .with_disabled(false),
            )
            .choice(SegmentedChoice::icon_only(
                "b",
                "Choice B",
                MaterialSymbol::Search.icon(),
                action(|| {}),
            ))
            .single(&theme, "a");
        assert!(seg1.is_some());
        let seg2 = segmented_control(
            &theme,
            "seg-helper",
            "Helper",
            "x",
            260.,
            [
                SegmentedChoice::new("x", "X", action(|| {})),
                SegmentedChoice::new("y", "Y", action(|| {})).with_disabled(true),
            ],
        );
        assert!(seg2.is_some());

        let queue: SnackbarQueue<&'static str> = SnackbarQueue::default();
        let queue_copy = queue;
        assert_eq!(queue_copy.pending_len(), 0);
        assert!(!queue.is_paused());
        assert_eq!(queue.deadline(), None);
        let t1 = queue
            .push(
                "one",
                SnackbarDuration::Short,
                false,
                Duration::from_secs(10),
            )
            .unwrap();
        let raw_id: SnackbarId = t1.id();
        let ticket_back = SnackbarTicket::from(raw_id);
        assert_eq!(ticket_back.get(), t1.get());
        assert_eq!(
            queue.push(
                "bad",
                SnackbarDuration::Short,
                false,
                Duration::from_secs(5)
            ),
            None
        );
        assert!(!queue.set_hovered(true, Duration::from_secs(5)));
        assert_eq!(queue.act(t1, Duration::from_secs(5)), None);
        assert_eq!(queue.dismiss(t1, Duration::from_secs(5)), None);
        assert_eq!(queue.expire(Duration::from_secs(5)), None);

        assert!(queue.pause(Duration::from_secs(11)));
        assert!(queue.is_paused());
        assert_eq!(queue.deadline(), None);
        assert!(!queue.pause(Duration::from_secs(11)));
        assert_eq!(queue.expire(Duration::from_secs(99)), None);
        assert!(queue.resume(Duration::from_secs(100)));
        assert!(queue.deadline().is_some());
        let _t2 = queue
            .push(
                "two",
                SnackbarDuration::Short,
                true,
                Duration::from_secs(100),
            )
            .unwrap();
        assert_eq!(queue.pending_len(), 1);
        assert_eq!(queue.current().map(|(_, v)| v), Some("one"));
        assert_eq!(queue.expire(Duration::from_secs(120)), Some("one"));
        let (t2_cur, val2) = queue.current().unwrap();
        assert_eq!(val2, "two");
        assert_eq!(queue.act(t2_cur, Duration::from_secs(121)), Some("two"));

        let t3 = queue
            .push(
                "three",
                SnackbarDuration::Short,
                false,
                Duration::from_secs(122),
            )
            .unwrap();
        let dismiss_act = queue.dismiss_action(t3, || Duration::from_secs(123));
        let mut harness = Harness::open(320., 160., |wake| {
            WeaveApp::new(
                move || wake.wake(),
                move |_| {
                    let t = DesktopTheme::dark(Density::Compact);
                    let act = dismiss_act.clone();
                    move || {
                        View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                            .children([t.button("sb-dis", "Dismiss", act.clone())])
                    }
                },
            )
        });
        harness.runtime_mut().activate("sb-dis").unwrap();
        assert_eq!(queue.current(), None);

        let tip = TooltipState::default();
        assert_eq!(tip.active(), None);
        assert!(!tip.is_active("a"));
        assert!(!tip.is_persistent());
        tip.activate("a");
        assert!(tip.is_active("a"));
        assert!(!tip.is_persistent());
        tip.activate_persistent("b");
        assert!(tip.is_active("b"));
        assert!(tip.is_persistent());
        let unchanged = tip.update(TooltipInput {
            now_ms: Some(10.),
            ..TooltipInput::default()
        });
        assert!(!unchanged.changed);
        let placed = tip.place(
            Rect::new(100., 100., 40., 32.),
            (120., 32.),
            Rect::new(0., 0., 800., 600.),
            TooltipSide::Above,
        );
        assert!(placed.is_some());
        let tip_dismiss = tip.dismiss_action();
        let mut h2 = Harness::open(320., 160., |wake| {
            WeaveApp::new(
                move || wake.wake(),
                move |_| {
                    let t = DesktopTheme::dark(Density::Compact);
                    let act = tip_dismiss.clone();
                    move || {
                        View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                            .children([t.button("tip-dis", "Dismiss tip", act.clone())])
                    }
                },
            )
        });
        h2.runtime_mut().activate("tip-dis").unwrap();
        assert_eq!(tip.active(), None);
    });
}

#[test]
fn stale_snackbar_actions_keep_the_current_hover_pause_intact() {
    let ((), owner) = scope(|| {
        #[derive(Clone)]
        struct Controls(SnackbarQueue<&'static str>);
        let controls = Controls(SnackbarQueue::new());
        let queue = controls.clone().0;
        let old = queue
            .push("old", SnackbarDuration::Short, true, Duration::ZERO)
            .unwrap();
        let now = Duration::from_secs(1);
        let next = queue
            .push("next", SnackbarDuration::Short, false, now)
            .unwrap();
        assert_eq!(controls.0.act(old, now), Some("old"));
        assert!(queue.pause(now));
        let later = Duration::from_secs(90);
        assert_eq!(queue.dismiss(old, later), None);
        assert_eq!(queue.act(old, later), None);
        assert!(queue.is_paused());
        assert_eq!(queue.current(), Some((next, "next")));
        assert!(queue.resume(later));
        assert!(queue.deadline().unwrap() > later);
    });
    owner.dispose();
}

#[test]
fn making_an_active_tooltip_persistent_only_notifies_persistence_readers() {
    use std::cell::Cell;
    use std::rc::Rc;
    use weave_reactive::effect;

    let ((), owner) = scope(|| {
        let state = TooltipState::new();
        let changes = Rc::new(Cell::new(0));
        let count = changes.clone();
        effect(move || {
            let _ = state.active();
            count.set(count.get() + 1);
        });
        state.activate("settings");
        assert_eq!(changes.get(), 2);
        state.activate_persistent("settings");
        assert_eq!(changes.get(), 2);
        assert!(state.is_persistent());
        assert!(state.dismiss());
        assert!(!state.dismiss());
        assert_eq!(changes.get(), 3);
    });
    owner.dispose();
}

#[test]
fn search_uses_original_indices_and_clears_the_selection_as_results_change() {
    let _scope = scope(|| {
        let search = SearchState::new();
        search.open();
        let names = ["Notes", "清單 A", "Browser", "清單 B"];
        let results = || search.filter_indices(&names, |s| *s);
        assert_eq!(results(), [0, 1, 2, 3]);
        search.last(names.len());
        search.set_query(" 清單 ");
        assert_eq!(search.selected(), None);
        assert_eq!(results(), [1, 3]);
        assert_eq!(search.down(results().len()), Some(0));
        assert_eq!(names[results()[search.selected().unwrap()]], "清單 A");

        search.set_query("BROWSE");
        assert_eq!(search.selected(), None);
        assert_eq!(results(), [2]);
        search.set_query("missing");
        assert!(results().is_empty());
        assert_eq!(
            search.handle_key(&key(Key::Enter), 0),
            SearchKeyOutcome::Confirm(None)
        );
        search.set_query("   ");
        assert_eq!(results(), [0, 1, 2, 3]);
        assert!(search.is_open());
    });
}
