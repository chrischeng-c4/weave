use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use surface::{Color, Node, Rect, Role, Style};
use surface_app::{Key, KeyPress, Modifiers, Runtime, View};
use weave_desktop::{WeaveApp, action, testing::Harness};
use weave_reactive::{effect, scope, signal};
use weave_surface::desktop::{
    BannerSeverity, BannerView, Density, DesktopTheme, MaterialSymbol, MotionScheme,
    ReactiveDesktopTheme, SearchKeyOutcome, SearchState, SegmentedChoice, SegmentedControl,
    SnackbarDuration, SnackbarQueue, TargetMode, TooltipInput, TooltipSide, TooltipState,
    segmented_control_multi,
};

fn bounds_of(harness: &Harness, id: &str) -> Rect {
    let node_id = harness
        .runtime()
        .dom()
        .by_id(id)
        .unwrap_or_else(|| panic!("missing node id `{id}`"));
    harness.runtime().computed().expect("layout computed").nodes[node_id.index()].bounds
}

#[test]
fn desktop_theme_defaults_palette_override_syncs_disabled_and_reactive_density() {
    let baseline = DesktopTheme::dark(Density::Compact);
    let custom_primary = Color::rgb(122, 162, 247);
    let custom_surface = Color::rgb(0x14, 0x25, 0x2c);
    let custom_on_surface = Color::rgb(0xe1, 0xe8, 0xec);
    let theme = DesktopTheme::dark(Density::Compact).with_colors(|c| {
        c.primary = custom_primary;
        c.secondary = custom_primary;
        c.surface = custom_surface;
        c.on_surface = custom_on_surface;
    });

    assert!(theme.is_dark());
    assert_eq!(theme.density(), Density::Compact);
    assert_eq!(theme.target_mode(), TargetMode::Auto);
    assert_eq!(theme.motion_scheme(), MotionScheme::Expressive);
    assert_eq!(theme.colors().primary, custom_primary);
    assert_eq!(theme.theme().primary, custom_primary);
    assert_ne!(
        theme.theme().disabled,
        baseline.theme().disabled,
        "M1: with_colors must recompute Theme.disabled from custom surface/on_surface"
    );

    let seeded = DesktopTheme::from_seed(Color::rgb(0, 120, 212), false, Density::Dense);
    assert!(!seeded.is_dark());
    assert_eq!(seeded.density(), Density::Dense);

    // L8: ReactiveDesktopTheme tracks Density reactively via weave-reactive signals.
    let _scope = scope(|| {
        let reactive = ReactiveDesktopTheme::dark(Density::Compact);
        let observed = Rc::new(Cell::new(Density::Standard));
        let observed_ref = Rc::clone(&observed);
        effect(move || {
            observed_ref.set(reactive.current().density());
        });
        assert_eq!(observed.get(), Density::Compact);
        reactive.set_density(Density::Dense);
        assert_eq!(observed.get(), Density::Dense);
        assert_eq!(reactive.density(), Density::Dense);
    });
}

#[test]
fn compact_segmented_control_renders_32px_and_supports_styled_options() {
    let (mut harness, selected_read) = {
        let mut selected_handle = None;
        let harness = Harness::open(480., 280., |wake| {
            let (app, read) = WeaveApp::with_state(
                move || wake.wake(),
                |_| {
                    let (mode, set_mode) = signal("flag-inherit");
                    let theme = DesktopTheme::dark(Density::Compact);
                    let view = move || {
                        let seg = SegmentedControl::new("flag-segments", "Auto-Ask")
                            .width(300.)
                            .single_line_labels(true)
                            .choices([
                                SegmentedChoice::set_signal(
                                    "flag-inherit",
                                    "Inherit",
                                    set_mode,
                                    "flag-inherit",
                                ),
                                SegmentedChoice::set_signal("flag-on", "On", set_mode, "flag-on"),
                                SegmentedChoice::set_signal(
                                    "flag-off", "Off", set_mode, "flag-off",
                                ),
                            ])
                            .single(&theme, mode.get())
                            .expect("valid compact 3-state segmented control");
                        let dense_no_check = SegmentedControl::new("sort-segments", "Sort")
                            .width(272.)
                            .density(Density::Dense)
                            .text_scale(0.8)
                            .show_selected_icon(false)
                            .single_line_labels(true)
                            .choices([
                                SegmentedChoice::new("sort-m", "Manual", action(|| {})),
                                SegmentedChoice::new("sort-s", "Status", action(|| {})),
                                SegmentedChoice::new("sort-n", "Name", action(|| {})),
                                SegmentedChoice::new("sort-r", "Recent", action(|| {})),
                            ])
                            .single(&theme, "sort-m")
                            .expect("valid dense no-check segmented control");
                        View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                            .children([seg, dense_no_check])
                    };
                    (mode, view)
                },
            );
            selected_handle = Some(read);
            app
        });
        (harness, selected_handle.expect("state returned"))
    };

    harness.draw();
    let face_bounds = bounds_of(&harness, "flag-on-face");
    assert!(
        (face_bounds.height - 32.0).abs() <= 0.5,
        "expected 32px Compact face height, got {}",
        face_bounds.height
    );
    let dense_face = bounds_of(&harness, "sort-m-face");
    assert!(
        (dense_face.height - 28.0).abs() <= 0.5,
        "expected 28px Dense face height with show_selected_icon(false), got {}",
        dense_face.height
    );
    assert!(
        harness.runtime().dom().by_id("flag-inherit-icon").is_some(),
        "default show_selected_icon(true) must render active check icon `{}`",
        "flag-inherit-icon"
    );
    assert!(
        harness.runtime().dom().by_id("sort-m-icon").is_none(),
        "show_selected_icon(false) must omit the active check icon"
    );

    harness
        .runtime_mut()
        .activate("flag-on")
        .expect("activate On");
    assert_eq!(selected_read.get(), "flag-on");

    harness
        .runtime_mut()
        .activate("flag-off")
        .expect("activate Off");
    assert_eq!(selected_read.get(), "flag-off");
}

#[test]
fn multi_select_segmented_control_toggles_independent_choices() {
    let (app, state) = WeaveApp::with_state(
        || {},
        |_| {
            let (active, set_active) = signal(vec!["fmt-bold"]);
            let theme = DesktopTheme::light(Density::Compact);
            let view = move || {
                let current = active.get();
                let toggle = |id: &'static str| {
                    action(move || {
                        set_active.update(|list| {
                            if let Some(pos) = list.iter().position(|item| *item == id) {
                                list.remove(pos);
                            } else {
                                list.push(id);
                            }
                        });
                    })
                };
                let seg = segmented_control_multi(
                    &theme,
                    "fmt-segments",
                    "Formatting",
                    &current,
                    260.,
                    [
                        SegmentedChoice::new("fmt-bold", "Bold", toggle("fmt-bold")),
                        SegmentedChoice::new("fmt-italic", "Italic", toggle("fmt-italic")),
                    ],
                )
                .expect("valid multi-select segmented control");
                View::new(Node::new(Role::Window, "Test").styled(Style::column())).children([seg])
            };
            (active, view)
        },
    );

    let mut runtime = Runtime::new(app).expect("runtime builds");
    runtime.activate("fmt-italic").expect("toggle italic on");
    assert_eq!(state.get(), vec!["fmt-bold", "fmt-italic"]);
    runtime.activate("fmt-bold").expect("toggle bold off");
    assert_eq!(state.get(), vec!["fmt-italic"]);
}

#[test]
fn banner_action_and_dismiss_wire_cleanly() {
    let (app, (restarted, dismissed)) = WeaveApp::with_state(
        || {},
        |_| {
            let (restarted, set_restarted) = signal(false);
            let (dismissed, set_dismissed) = signal(false);
            let theme = DesktopTheme::dark(Density::Compact);
            let view = move || {
                let mut children = Vec::new();
                if !dismissed.get() {
                    children.push(
                        BannerView::new("shell-exit", "The shell ended with code 1.")
                            .severity(BannerSeverity::Error)
                            .symbol(MaterialSymbol::Error)
                            .action(
                                "start-again",
                                "Start again",
                                action(move || set_restarted.set(true)),
                            )
                            .on_dismiss(action(move || set_dismissed.set(true)))
                            .build(&theme),
                    );
                }
                View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                    .children(children)
            };
            ((restarted, dismissed), view)
        },
    );

    let mut runtime = Runtime::new(app).expect("runtime");
    assert!(runtime.dom().by_id("shell-exit").is_some());
    runtime.activate("start-again").expect("activate action");
    assert!(restarted.get());
    assert!(!dismissed.get());

    runtime
        .activate("shell-exit-dismiss")
        .expect("activate dismiss");
    assert!(dismissed.get());
    assert!(runtime.dom().by_id("shell-exit").is_none());
}

#[test]
fn tooltip_copy_reactive_persistent_snackbar_hover_pause_and_search_state() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<TooltipState>();

    let _scope = scope(|| {
        // TooltipState: Copy, hover delay, reactive is_persistent(), dismiss, placement flip.
        let tooltip = TooltipState::new();
        let persistent_seen = Rc::new(Cell::new(false));
        let persistent_ref = Rc::clone(&persistent_seen);
        effect(move || {
            persistent_ref.set(tooltip.is_persistent());
        });
        assert!(!persistent_seen.get());

        tooltip.activate_persistent("rich-anchor");
        assert!(tooltip.is_active("rich-anchor"));
        assert!(
            persistent_seen.get(),
            "L2: is_persistent() must be reactive"
        );
        assert!(tooltip.dismiss());
        assert!(!persistent_seen.get());

        assert!(
            tooltip
                .update(TooltipInput {
                    now_ms: Some(0.),
                    hovered_anchor: Some("btn-1"),
                    ..Default::default()
                })
                .request_next
        );
        assert_eq!(tooltip.active(), None);
        assert!(
            tooltip
                .update(TooltipInput {
                    now_ms: Some(500.),
                    hovered_anchor: Some("btn-1"),
                    ..Default::default()
                })
                .changed
        );
        assert!(tooltip.is_active("btn-1"));
        assert!(tooltip.dismiss());
        assert_eq!(tooltip.active(), None);
        let placed = tooltip
            .place(
                Rect::new(100., 6., 40., 28.),
                (120., 28.),
                Rect::new(0., 0., 400., 300.),
                TooltipSide::Above,
            )
            .expect("tooltip placed");
        assert_eq!(placed.side, TooltipSide::Below);

        // SnackbarQueue (delegating to RawSnackbarQueue): FIFO + hover-pause + act/dismiss.
        let queue = SnackbarQueue::<&'static str>::new();
        let t0 = Duration::from_secs(0);
        let id1 = queue
            .push("Saved", SnackbarDuration::Short, false, t0)
            .unwrap();
        let id2 = queue
            .push("Synced", SnackbarDuration::Short, false, t0)
            .unwrap();
        let id3 = queue
            .push("Undo delete", SnackbarDuration::Short, true, t0)
            .unwrap();
        assert_eq!(queue.current(), Some((id1, "Saved")));
        assert_eq!(queue.pending_len(), 2);
        assert_eq!(queue.deadline(), Some(Duration::from_secs(4)));

        // Pause after 1s (3s left); stay hovered past original 4s deadline -> does NOT expire.
        assert!(queue.pause(Duration::from_secs(1)));
        assert!(queue.is_paused());
        assert_eq!(queue.deadline(), None);
        assert_eq!(queue.expire(Duration::from_secs(10)), None);
        assert_eq!(queue.current(), Some((id1, "Saved")));

        // Resume at t=10s -> expires at t=13s and promotes "Synced" (deadline t=17s).
        assert!(queue.resume(Duration::from_secs(10)));
        assert_eq!(queue.deadline(), Some(Duration::from_secs(13)));
        assert_eq!(queue.expire(Duration::from_secs(12)), None);
        assert_eq!(queue.expire(Duration::from_secs(13)), Some("Saved"));
        assert_eq!(queue.current(), Some((id2, "Synced")));
        assert_eq!(queue.deadline(), Some(Duration::from_secs(17)));

        // Dismiss "Synced" -> promotes actionable "Undo delete" (no auto-timeout).
        assert_eq!(queue.dismiss(id2, Duration::from_secs(14)), Some("Synced"));
        assert_eq!(queue.current(), Some((id3, "Undo delete")));
        assert_eq!(queue.deadline(), None);
        assert_eq!(queue.act(id3, Duration::from_secs(20)), Some("Undo delete"));
        assert_eq!(queue.current(), None);

        // SearchState: query filtering + roving candidate index + key routing.
        let search = SearchState::new();
        search.open();
        search.set_query("ma");
        let labels = ["main.rs", "cargo.toml", "markdown.md"];
        let matches = search.filter_indices(&labels, |s| s);
        assert_eq!(matches, vec![0, 2]);
        assert_eq!(search.down(matches.len()), Some(0));
        assert_eq!(search.down(matches.len()), Some(1));
        assert_eq!(search.down(matches.len()), Some(0));
        assert_eq!(search.up(matches.len()), Some(1));

        let enter = KeyPress::new(Key::Enter, Modifiers::default());
        assert_eq!(
            search.handle_key(&enter, matches.len()),
            SearchKeyOutcome::Confirm(Some(1))
        );
        let esc = KeyPress::new(Key::Escape, Modifiers::default());
        assert_eq!(
            search.handle_key(&esc, matches.len()),
            SearchKeyOutcome::Dismissed
        );
        assert!(!search.is_open());
        assert_eq!(search.selected(), None);
    });
}
