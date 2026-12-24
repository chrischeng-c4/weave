//! Surface components that follow signals (ADR 0032).
//!
//! The tests click the plain buttons from a script, so the focus stays where
//! it is. `#heard` shows what the island heard from the user.

use weave::{View, WriteSignal, island, show, signal, view};
use weave_surface::{
    BottomSheetOptions, ButtonAction, ButtonOptions, CheckboxOptions, ChipAction, ChipKind,
    ChipOptions, DialogOptions, Href, MaterialSymbol, NavDestination, NavDrawerOptions,
    NavDrawerSection, ProgressIndicatorOptions, RadioOptions, SelectOptions, SideSheetOptions,
    SwitchOptions, TabItem, TabsOptions, TextFieldKind, TextFieldLines, TextFieldOptions,
    bottom_sheet, button, checkbox, chip, dialog, live, live_tabs, nav_drawer, on_event,
    progress_indicator, radio, select, selected_tab, side_sheet, switch, tabs, text_field,
};

/// The first value of the password field. It must not be in the HTML.
pub const FIRST_SECRET: &str = "never-in-the-html";

fn set(id: &'static str, action: impl Fn() + 'static) -> View {
    view! { <button id=id type="button" on:click=move |_| action()>{id}</button> }
}

fn say(set_heard: WriteSignal<String>, line: &str) {
    set_heard.update(|heard| {
        heard.push_str(line);
        heard.push(';');
    });
}

#[island]
pub fn Live(asking: bool, odd_values: bool) -> View {
    let (heard, set_heard) = signal(String::new());
    let (name, set_name) = signal("first".to_owned());
    let (secret, set_secret) = signal(FIRST_SECRET.to_owned());
    let (error, set_error) = signal(None::<String>);
    let (off, set_off) = signal(false);
    let (agree, set_agree) = signal(false);
    let (size, set_size) = signal("s");
    let (open, set_open) = signal(asking);
    let (tab, set_tab) = signal(0_usize);
    let (on, set_on) = signal(false);
    let (done, set_done) = signal(0.25_f32);
    let (more, set_more) = signal(false);

    let name_field = move |id: &str| {
        text_field(
            TextFieldOptions::new(id, "name", "Name")
                .autocomplete("username")
                .counter(10)
                .live_value(live(name))
                .live_error(live(error))
                .live_disabled(live(off))
                .on_input(on_event(move |event| {
                    let text = event.target_value().unwrap_or_default();
                    say(set_heard, &format!("input {text}"));
                    set_name.set(text);
                }))
                .on_change(on_event(move |_| say(set_heard, "change"))),
        )
    };
    let secret_field = text_field(
        TextFieldOptions::new("secret", "secret", "Password")
            .kind(TextFieldKind::Password)
            .autocomplete("current-password")
            .live_value(live(secret))
            .on_input(on_event(move |event| {
                set_secret.set(event.target_value().unwrap_or_default());
            })),
    );
    let save = button(
        ButtonOptions::new(
            "save",
            "Save",
            ButtonAction::Command(on_event(move |_| say(set_heard, "save"))),
        )
        .live_disabled(live(off)),
    );
    let next = button(
        ButtonOptions::new(
            "next",
            "Next",
            ButtonAction::Link(Href::new("/next").expect("a valid link")),
        )
        .live_disabled(live(off)),
    );
    let agree_box = checkbox(
        CheckboxOptions::new("agree", "agree", "Agree")
            .live_checked(live(agree))
            .live_disabled(live(off))
            .on_change(on_event(move |event| {
                let now = event.target_checked().unwrap_or_default();
                say(set_heard, &format!("agree {now}"));
                set_agree.set(now);
            })),
    );
    let size_radio = move |id: &'static str| {
        radio(
            RadioOptions::new(id, "size", id, id)
                .live_checked(live(move || size.get() == id))
                .on_change(on_event(move |_| {
                    say(set_heard, &format!("size {id}"));
                    set_size.set(id);
                })),
        )
    };
    let question = dialog(
        DialogOptions::new("question", "Discard?")
            .live_open(live(open))
            .on_close(on_event(move |_| {
                say(set_heard, "close");
                set_open.set(false);
            })),
    );
    let views = live_tabs(
        TabsOptions::new("views", "Views")
            .tab(TabItem::new("one", "One", view! { <p>"One"</p> }))
            .tab(TabItem::new("two", "Two", view! { <p>"Two"</p> }))
            .on_change(on_event(move |event| {
                if let Some(index) = selected_tab(&event) {
                    say(set_heard, &format!("tab {index}"));
                    set_tab.set(index);
                }
            })),
        live(tab),
    );
    let filter = chip(
        ChipOptions::new("filter", "Filter")
            .kind(ChipKind::Filter)
            .action(ChipAction::Command(on_event(move |_| {
                set_on.update(|on| *on = !*on);
            })))
            .live_selected(live(on)),
    );
    let progress = progress_indicator(
        ProgressIndicatorOptions::linear("progress", "Progress").live_value(live(done)),
    );

    // Values that the browser changes when it takes them. No user did that.
    let odd_field = move |id: &'static str, kind, first: &str| {
        let (value, set_value) = signal(first.to_owned());
        let field = text_field(
            TextFieldOptions::new(id, id, id)
                .kind(kind)
                .autocomplete("off")
                .live_value(live(value))
                .on_input(on_event(move |event| {
                    let text = event.target_value().unwrap_or_default();
                    say(set_heard, &format!("{id} {text}"));
                    set_value.set(text);
                })),
        );
        view! { <div>{field}<p id=format!("{id}-signal")>{value}</p></div> }
    };
    let odd = odd_values.then(|| {
        view! {
            <div>
                {odd_field("amount", TextFieldKind::Number, "1,5")}
                {odd_field("mail", TextFieldKind::Email, " a@b.com ")}
            </div>
        }
    });
    let area = move |id: &'static str, first: &str| {
        let (value, set_value) = signal(first.to_owned());
        text_field(
            TextFieldOptions::new(id, id, id)
                .lines(TextFieldLines::Grow)
                .live_value(live(value))
                .live_supporting_text(live(error))
                .on_input(on_event(move |event| {
                    let text = event.target_value().unwrap_or_default();
                    say(set_heard, &format!("{id} {}", text.escape_debug()));
                    set_value.set(text);
                }))
                .on_change(on_event(move |_| say(set_heard, &format!("{id} change")))),
        )
    };
    let bio = area("bio", "line\r\nbreak");
    let (crlf, set_crlf) = signal(false);
    let late_area = show(crlf, move || area("late-bio", "a\r\nb"), || ());

    let wifi = switch(SwitchOptions::new("wifi", "wifi", "Wi-Fi").live_checked(live(agree)));
    let (broken, set_broken) = signal(None::<String>);
    let choice = select(
        SelectOptions::new("choice", "choice", "Choice")
            .option("1", "One")
            .live_error(live(broken)),
    );
    let (panels, set_panels) = signal(false);
    let below = bottom_sheet(BottomSheetOptions::new("below", "Below").live_open(live(panels)));
    let aside = side_sheet(SideSheetOptions::new("aside", "Aside").live_open(live(panels)));
    let drawer = nav_drawer(
        NavDrawerOptions::new("drawer", "Drawer")
            .section(NavDrawerSection::new([NavDestination::new(
                "home",
                "Home",
                Href::new("/").expect("a valid link"),
                MaterialSymbol::List,
            )]))
            .live_open(live(panels)),
    );

    // Tabs in the panel of other tabs.
    let inner = tabs(
        TabsOptions::new("inner", "Inner")
            .tab(TabItem::new("a", "A", view! { <p>"A"</p> }))
            .tab(TabItem::new("b", "B", view! { <p>"B"</p> })),
    )
    .expect("valid tabs");
    let (outer, set_outer) = signal(0_usize);
    let nested = live_tabs(
        TabsOptions::new("outer", "Outer")
            .tab(TabItem::new("x", "X", inner))
            .tab(TabItem::new("y", "Y", view! { <p>"Y"</p> }))
            .on_change(on_event(move |event| {
                if let Some(index) = selected_tab(&event) {
                    say(set_heard, &format!("outer {index}"));
                    set_outer.set(index);
                }
            })),
        live(outer),
    );

    // Built in the browser only, after a click.
    let late = show(more, move || name_field("late"), || ());

    view! {
        <div id="live" on:mount=crate::mark_ready>
            {set("set-name", move || set_name.set("host".to_owned()))}
            {set("set-long", move || set_name.set("eleven char".to_owned()))}
            {set("set-secret", move || set_secret.set("other".to_owned()))}
            {set("fail", move || set_error.set(Some("<b>&\"'".to_owned())))}
            {set("mend", move || set_error.set(None))}
            {set("turn-off", move || set_off.set(true))}
            {set("turn-on", move || set_off.set(false))}
            {set("check", move || set_agree.set(true))}
            {set("uncheck", move || set_agree.set(false))}
            {set("large", move || set_size.set("l"))}
            {set("ask", move || set_open.set(true))}
            {set("drop", move || set_open.set(false))}
            {set("second", move || set_tab.set(1))}
            {set("select", move || set_on.set(true))}
            {set("work", move || set_done.set(0.5))}
            {set("more", move || set_more.update(|more| *more = !*more))}
            <p id="heard">{heard}</p>
            <p id="secret-length">{move || secret.with(String::len)}</p>
            // Chrome writes a hint to the console for a password outside a form.
            <form>
                {name_field("name")}
                {secret_field}
            </form>
            {save}
            {next}
            {agree_box}
            {size_radio("s")}
            {size_radio("m")}
            {size_radio("l")}
            {views}
            {filter}
            {progress}
            {question}
            {late}
            {set("late-area", move || set_crlf.set(true))}
            {set("break", move || set_broken.set(Some("Choose one".to_owned())))}
            {set("panels", move || set_panels.set(true))}
            {set("no-panels", move || set_panels.set(false))}
            {odd}
            {bio}
            {late_area}
            {wifi}
            {choice}
            {nested}
            {below}
            {aside}
            {drawer}
        </div>
    }
}
