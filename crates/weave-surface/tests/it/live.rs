//! The server side of signals in Surface components (ADR 0032).

use std::cell::Cell;
use std::rc::Rc;

use weave::{ReadSignal, View, render, signal};
use weave_surface::{
    BottomSheetOptions, ButtonAction, ButtonOptions, CheckboxOptions, ChipAction, ChipKind,
    ChipOptions, DialogOptions, Href, NavDestination, NavDrawerOptions, NavDrawerSection,
    ProgressIndicatorOptions, RadioOptions, SelectOptions, SideSheetOptions, SwitchOptions,
    TabItem, TabsOptions, TextFieldKind, TextFieldLines, TextFieldOptions, WeaveHandler, WeaveHost,
    bottom_sheet, button, checkbox, chip, dialog, live, live_tabs, nav_drawer, progress_indicator,
    radio, select, side_sheet, switch, tabs, text_field,
};

const NASTY: &str = "<b>&\"'";

fn html(view: Option<View>) -> String {
    render(view.expect("valid options")).html
}

/// The start tag of the element with this ID.
fn tag<'a>(html: &'a str, id: &str) -> &'a str {
    let at = html.find(&format!(" id=\"{id}\"")).expect("the element");
    let start = html[..at].rfind('<').expect("its start");
    let end = html[at..].find('>').expect("its end");
    &html[start..=at + end]
}

fn command() -> ButtonAction<WeaveHost> {
    ButtonAction::Command(WeaveHandler::noop())
}

#[test]
fn a_live_text_field_has_its_first_values_escaped_once() {
    let (value, _) = signal(NASTY.to_owned());
    let (error, _) = signal(Some(NASTY.to_owned()));
    let html = html(text_field(
        TextFieldOptions::new("name", "name", "Name")
            .live_value(live(value))
            .live_error(live(error)),
    ));
    let input = tag(&html, "name");
    assert!(input.contains("value=\"&lt;b&gt;&amp;&quot;&#39;\""));
    assert!(input.contains("aria-invalid=\"true\""));
    assert!(html.contains(">&lt;b&gt;&amp;\"'</p>"), "{html}");
    assert!(!html.contains("&amp;lt;"));
    assert!(html.contains("sm-text-field--error"));
}

#[test]
fn a_live_textarea_keeps_a_line_break_at_the_start() {
    let (value, _) = signal("\nfirst".to_owned());
    let html = html(text_field(
        TextFieldOptions::new("bio", "bio", "Bio")
            .lines(TextFieldLines::Grow)
            .live_value(live(value)),
    ));
    assert!(html.contains(">\n\nfirst</textarea>"), "{html}");
}

#[test]
fn none_writes_no_text_and_no_attribute() {
    let (error, _) = signal(None::<String>);
    let field = html(text_field(
        TextFieldOptions::new("name", "name", "Name").live_error(live(error)),
    ));
    assert!(!tag(&field, "name").contains("aria-invalid"));
    // The line is there for later, and nobody sees it.
    assert!(tag(&field, "name-support").contains(" hidden"));

    let link = |disabled: bool| {
        let (disabled, _) = signal(disabled);
        let to = Href::new("/next?a=1&b=2").expect("a valid link");
        html(button(
            ButtonOptions::new("next", "Next", ButtonAction::Link(to))
                .live_disabled(live(disabled)),
        ))
    };
    assert!(tag(&link(false), "next").contains("href=\"/next?a=1&amp;b=2\""));
    assert!(!tag(&link(true), "next").contains("href"));
}

#[test]
fn a_signal_and_a_closure_give_the_html_of_the_fixed_option() {
    let fixed = html(button(
        ButtonOptions::new("save", "Save", command()).disabled(true),
    ));
    let (busy, _) = signal(true);
    let of = |source| {
        html(button(
            ButtonOptions::new("save", "Save", command()).live_disabled(source),
        ))
    };
    assert_eq!(of(live(busy)), fixed);
    assert_eq!(of(live(move || busy.get())), fixed);
    assert!(tag(&fixed, "save").contains(" disabled"));
}

#[test]
fn the_server_reads_a_source_once() {
    let reads = Rc::new(Cell::new(0));
    let count = Rc::clone(&reads);
    let (text, set_text) = signal("first".to_owned());
    let options = TextFieldOptions::new("name", "name", "Name").live_value(live(move || {
        count.set(count.get() + 1);
        text.get()
    }));
    set_text.set("later".to_owned());
    let html = html(text_field(options));
    assert!(tag(&html, "name").contains("value=\"first\""));
    assert_eq!(reads.get(), 1);
}

#[test]
fn live_options_and_their_views_are_send() {
    fn send<T: Send>(value: T) -> T {
        value
    }
    let (on, _): (ReadSignal<bool>, _) = signal(true);
    let options = send(TextFieldOptions::<WeaveHost>::new("a", "a", "A").live_disabled(live(on)));
    let view = send(text_field(options));
    // Another thread has no signals. The view needs none.
    let html = std::thread::spawn(move || html(view)).join().unwrap();
    assert!(tag(&html, "a").contains(" disabled"));
}

#[test]
fn a_password_is_never_in_the_html() {
    let (secret, _) = signal("hunter2".to_owned());
    let html = html(text_field(
        TextFieldOptions::new("secret", "secret", "Password")
            .kind(TextFieldKind::Password)
            .value("hunter2")
            .live_value(live(secret)),
    ));
    assert!(tag(&html, "secret").contains("type=\"password\""));
    assert!(!html.contains("hunter2"), "{html}");
}

#[test]
fn each_component_writes_its_first_state() {
    let (on, _) = signal(true);
    let checked = [
        html(checkbox(
            CheckboxOptions::new("a", "a", "A").live_checked(live(on)),
        )),
        html(switch(
            SwitchOptions::new("a", "a", "A").live_checked(live(on)),
        )),
        html(radio(
            RadioOptions::new("a", "a", "1", "A").live_checked(live(on)),
        )),
    ];
    for html in checked {
        assert!(tag(&html, "a").contains(" checked"), "{html}");
    }
    let open = [
        html(dialog(DialogOptions::new("d", "D").live_open(live(on)))),
        html(bottom_sheet(
            BottomSheetOptions::new("d", "D").live_open(live(on)),
        )),
        html(side_sheet(
            SideSheetOptions::new("d", "D").live_open(live(on)),
        )),
    ];
    for html in open {
        assert!(tag(&html, "d").contains(" open"), "{html}");
    }
    let home = NavDestination::new(
        "home",
        "Home",
        Href::new("/").unwrap(),
        weave_surface::MaterialSymbol::List,
    );
    let drawer = html(nav_drawer(
        NavDrawerOptions::new("n", "N")
            .section(NavDrawerSection::new([home]))
            .live_open(live(on)),
    ));
    assert!(drawer.contains("sm-drawer--open"), "{drawer}");

    let filter = html(chip(
        ChipOptions::new("c", "C")
            .kind(ChipKind::Filter)
            .action(ChipAction::Command(WeaveHandler::noop()))
            .live_selected(live(on)),
    ));
    assert!(filter.contains("aria-pressed=\"true\""), "{filter}");

    let (done, _) = signal(0.25_f32);
    let progress = html(progress_indicator(
        ProgressIndicatorOptions::linear("p", "P").live_value(live(done)),
    ));
    assert!(tag(&progress, "p").contains("aria-valuenow=\"25\""));

    let (error, _) = signal(Some("Choose one".to_owned()));
    let choice = html(select(
        SelectOptions::new("s", "s", "S")
            .option("1", "One")
            .live_error(live(error)),
    ));
    assert!(choice.contains(">Choose one</p>"), "{choice}");
}

fn two_tabs(active: usize) -> TabsOptions<'static, WeaveHost> {
    TabsOptions::new("t", "Views")
        .tab(TabItem::new("one", "One", View::Empty))
        .tab(TabItem::new("two", "Two", View::Empty))
        .active_index(active)
}

#[test]
fn live_tabs_write_the_html_of_tabs_with_the_same_index() {
    let (active, _) = signal(1_usize);
    let live_html = html(live_tabs(two_tabs(0), live(active)));
    assert_eq!(live_html, html(tabs(two_tabs(1))));
    assert!(tag(&live_html, "t-tab-two").contains("aria-selected=\"true\""));
    assert!(tag(&live_html, "t-tab-one").contains("aria-selected=\"false\""));

    let (active, _) = signal(2_usize);
    assert!(live_tabs(two_tabs(0), live(active)).is_none());
}
