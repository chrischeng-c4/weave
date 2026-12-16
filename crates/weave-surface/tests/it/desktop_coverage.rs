use surface::{Color, Node, Rect, Role, Style};
use surface_app::{NodeGeometry, View};
use surface_material::{
    BannerOptions, ColorScheme, CommandMenuMeasurement, CommandMenuOptions, MenuAnchor,
    MenuAtOptions, MenuTypeahead, Theme, shape::LayoutDirection,
};
use weave_desktop::{WeaveApp, action, testing::Harness};
use weave_reactive::{scope, signal};
use weave_surface::desktop::{
    BannerSeverity, BannerView, ContextMenuState, Density, DesktopMenuItem, DesktopTheme,
    MaterialSymbol, MenuController, MotionScheme, ReactiveDesktopTheme, TargetMode, anchored_menu,
    anchored_menu_with_typeahead_state, banner, banner_action, context_menu, context_menu_custom,
    context_menu_with_typeahead, menu_item, menu_separator,
};

#[test]
fn theme_and_banner_full_builder_api_coverage() {
    let _scope = scope(|| {
        let default_theme = DesktopTheme::default();
        assert!(!default_theme.is_dark());
        assert_eq!(default_theme.density(), Density::Standard);

        let (d_read, d_write) = signal(Density::Comfortable);
        let themed = DesktopTheme::light(Density::Standard)
            .with_density_signal(d_read)
            .with_target_mode(TargetMode::Touch)
            .with_coarse_pointer(true)
            .with_motion_scheme(MotionScheme::Standard)
            .with_color_scheme(
                ColorScheme::from_seed(Color::rgb(0x67, 0x50, 0xa4), true),
                true,
            );
        assert!(themed.is_dark());
        assert_eq!(themed.density(), Density::Comfortable);
        assert_eq!(themed.target_mode(), TargetMode::Touch);
        assert_eq!(themed.motion_scheme(), MotionScheme::Standard);
        let as_ref_theme: &Theme = themed.as_ref();
        assert!(as_ref_theme.is_dark);
        let raw_theme: Theme = themed.into();
        assert!(raw_theme.is_dark);
        let into_theme = DesktopTheme::from_theme(raw_theme).into_theme();
        assert_eq!(into_theme.target_mode, TargetMode::Auto);
        d_write.set(Density::Dense);

        let reactive = ReactiveDesktopTheme::light(Density::Compact);
        assert_eq!(reactive.density(), Density::Compact);
        let (sig_r, sig_w) = reactive.density_signal();
        sig_w.set(Density::Dense);
        assert_eq!(sig_r.get(), Density::Dense);
        assert_eq!(reactive.current().density(), Density::Dense);

        let act = banner_action("b-act", "Retry", action(|| {}));
        let v1 = banner(
            &default_theme,
            BannerOptions::new("b-direct", "Direct banner"),
            [act],
            Some(action(|| {})),
        );
        let v2 = BannerView::new("b-fluent", "Fluent banner")
            .title("Heads up")
            .severity(BannerSeverity::Warning)
            .symbol(MaterialSymbol::Warning)
            .icon(MaterialSymbol::Info.icon())
            .dismiss_label("Close banner")
            .direction(LayoutDirection::RightToLeft)
            .density(Density::Dense)
            .action("b-ok", "OK", action(|| {}))
            .action_with_disabled("b-dis", "Disabled", true, action(|| {}))
            .on_dismiss(action(|| {}))
            .build(&default_theme);

        let harness = Harness::open(480., 280., |wake| {
            WeaveApp::new(
                move || wake.wake(),
                |_| {
                    let t = DesktopTheme::default();
                    move || {
                        let a = BannerView::new("b-1", "Msg 1")
                            .title("Title")
                            .severity(BannerSeverity::Error)
                            .symbol(MaterialSymbol::Error)
                            .dismiss_label("Dismiss")
                            .direction(LayoutDirection::LeftToRight)
                            .density(Density::Compact)
                            .action("a1", "Act", action(|| {}))
                            .action_with_disabled("a2", "No", true, action(|| {}))
                            .on_dismiss(action(|| {}))
                            .build(&t);
                        let b = banner(
                            &t,
                            BannerOptions::new("b-2", "Msg 2"),
                            [banner_action("b2-act", "Go", action(|| {}))],
                            None,
                        );
                        View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                            .children([a, b])
                    }
                },
            )
        });
        assert!(harness.runtime().dom().by_id("b-1").is_some());
        assert!(harness.runtime().dom().by_id("b-2").is_some());
        drop((v1, v2));
    });
}

#[test]
fn desktop_menu_builders_context_and_anchored_controllers_coverage() {
    let _scope = scope(|| {
        let theme = DesktopTheme::dark(Density::Compact);

        let i1 = DesktopMenuItem::new("i1", "Alpha", action(|| {}))
            .leading_symbol(MaterialSymbol::Search)
            .trailing_symbol(MaterialSymbol::Check)
            .checked(false)
            .disabled(false)
            .into_entry();
        let i2 = DesktopMenuItem::new("i2", "Beta", action(|| {}))
            .leading_icon(MaterialSymbol::Info.icon().clone())
            .checked(true)
            .into_entry();
        let i3 = DesktopMenuItem::new("i3", "Gamma", action(|| {}))
            .trailing_icon(MaterialSymbol::Close.icon().clone())
            .checked(true)
            .disabled(true)
            .into_entry();
        let i4: weave_surface::desktop::MenuEntry<'_> =
            DesktopMenuItem::new("i4", "Delta", action(|| {})).into();
        let sep = menu_separator("sep-1");
        let plain = menu_item("i5", "Epsilon", action(|| {}));

        let m_basic = context_menu(
            &theme,
            MenuAtOptions::new("cm-1", "Menu", (10., 10.)),
            [i1, i2, i3, i4, sep, plain],
            action(|| {}),
        );
        let m_ta = context_menu_with_typeahead(
            &theme,
            MenuAtOptions::new("cm-2", "Menu TA", (10., 10.)),
            [menu_item("ta-1", "Apple", action(|| {}))],
            |_| action(|| {}),
            action(|| {}),
        );
        let m_custom = context_menu_custom(
            &theme,
            MenuAtOptions::new("cm-3", "Custom", (10., 10.)),
            [View::new(Node::new(Role::Text, "Row").id("row-1"))],
            action(|| {}),
        );
        let meas = CommandMenuMeasurement::default();
        let m_anc = anchored_menu(
            &theme,
            CommandMenuOptions {
                id: "am-1",
                label: "Anchored",
                trigger_id: "am-trig",
                open: true,
                direction: LayoutDirection::LeftToRight,
                preferred_width: 220.,
                restore_focus_to: None,
            },
            View::new(Node::new(Role::Button, "Open").id("am-trig")),
            [menu_item("am-i1", "First", action(|| {}))],
            action(|| {}),
            &meas,
        );
        let shared_ta = MenuTypeahead::shared();
        let m_anc_ta = anchored_menu_with_typeahead_state(
            &theme,
            CommandMenuOptions {
                id: "am-2",
                label: "Anchored TA",
                trigger_id: "am-trig-2",
                open: true,
                direction: LayoutDirection::LeftToRight,
                preferred_width: 220.,
                restore_focus_to: None,
            },
            View::new(Node::new(Role::Button, "Open 2").id("am-trig-2")),
            [menu_item("am-i2", "Second", action(|| {}))],
            &shared_ta,
            |_| action(|| {}),
            action(|| {}),
            &meas,
        );
        drop((m_basic, m_ta, m_custom, m_anc, m_anc_ta));

        let ctx = ContextMenuState::default();
        assert!(!ctx.is_open());
        assert_eq!(ctx.position(), None);
        assert_eq!(ctx.restore_focus_to(), None);
        assert_eq!(ctx.viewport(), None);
        assert_eq!(ctx.last_typeahead_target(), None);
        assert!(ctx.render(&theme, "c", "C", []).is_none());
        assert!(ctx.render_custom(&theme, "c", "C", 200., []).is_none());
        ctx.set_viewport(800., 600.);
        assert_eq!(ctx.viewport(), Some((800., 600.)));
        ctx.open_at((40., 50.));
        assert!(ctx.is_open());
        assert_eq!(ctx.position(), Some((40., 50.)));
        assert!(
            ctx.render(&theme, "c", "C", [menu_item("x", "X", action(|| {}))])
                .is_some()
        );
        ctx.open_at_with_focus((40., 50.), "trigger-btn");
        assert_eq!(ctx.restore_focus_to().as_deref(), Some("trigger-btn"));
        let _ta_handle = ctx.typeahead_state();
        assert!(
            ctx.render_custom(
                &theme,
                "c2",
                "C2",
                200.,
                [View::new(Node::new(Role::Text, "Custom").id("c-row"))]
            )
            .is_some()
        );
        ctx.close();
        assert!(!ctx.is_open());

        let ctrl = MenuController::default();
        assert!(!ctrl.is_open());
        assert_eq!(ctrl.density(), None);
        assert_eq!(ctrl.anchor(), None);
        assert_eq!(ctrl.last_typeahead_target(), None);
        assert!(
            ctrl.resolve_layout(&theme, 200., &[], LayoutDirection::LeftToRight)
                .is_none()
        );
        assert!(ctrl.render(&theme, "m", "M", "t", 200., []).is_none());
        ctrl.set_density(Some(Density::Dense));
        assert_eq!(ctrl.density(), Some(Density::Dense));
        let _ta2 = ctrl.typeahead_state();

        ctrl.toggle();
        assert!(ctrl.is_open());
        assert!(
            ctrl.render(
                &theme,
                "m-no-anchor",
                "M",
                "trig",
                200.,
                [menu_item("mi1", "Item", action(|| {}))]
            )
            .is_some()
        );

        let geom = NodeGeometry {
            bounds: Rect::new(10., 4., 100., 32.),
            clip: Rect::new(0., 0., 800., 600.),
            viewport: Rect::new(0., 0., 800., 600.),
            scroll_offset: (0., 0.),
            content_size: None,
            caret: None,
        };
        assert!(ctrl.update_from_geometry(geom));
        assert!(!ctrl.update_from_geometry(geom));
        assert!(ctrl.anchor().is_some());
        let entries = [
            menu_item("mi1", "One", action(|| {})),
            menu_separator("s1"),
            menu_item("mi2", "Two", action(|| {})),
        ];
        assert!(
            ctrl.resolve_layout(&theme, 220., &entries, LayoutDirection::RightToLeft)
                .is_some()
        );
        assert!(
            ctrl.render_with_direction(
                &theme,
                "m-rtl",
                "M",
                "trig",
                220.,
                LayoutDirection::RightToLeft,
                [menu_item("mi1", "One", action(|| {})), menu_separator("s1"),]
            )
            .is_some()
        );
        ctrl.set_anchor(MenuAnchor::from_rect(
            Rect::new(0., 0., 10., 10.),
            Rect::new(0., 0., 10., 10.),
        ));
        assert!(
            ctrl.render(
                &theme,
                "m-tiny",
                "M",
                "trig",
                220.,
                [menu_item("mi1", "One", action(|| {}))]
            )
            .is_some()
        );
        ctrl.set_anchor_rect(Rect::new(20., 40., 80., 32.), Rect::new(0., 0., 800., 600.));
        ctrl.toggle();
        assert!(!ctrl.is_open());
    });
}
