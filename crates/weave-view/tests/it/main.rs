//! Tests of the server renderer.

use std::cell::Cell;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use weave_reactive::{ReadSignal, on_cleanup, signal};
use weave_view::{
    For, ForProps, Head, HeadProps, IntoView, Show, ShowProps, View, el, island, island_from_json,
    render, render_with_head, render_with_head_bare_islands, show,
};

fn html(view: impl IntoView) -> String {
    render(view.into_view()).html
}

#[test]
fn element_with_attributes_and_children() {
    let view = el("p")
        .attr("class", "note")
        .child("Hello, ")
        .child(el("b").child("weave"));
    assert_eq!(html(view), "<p class=\"note\">Hello, <b>weave</b></p>");
}

#[test]
fn text_and_attribute_values_are_escaped() {
    let view = el("p")
        .attr("title", "a\"b<c>&")
        .child("<script>alert(1)</script> & more");
    assert_eq!(
        html(view),
        "<p title=\"a&quot;b&lt;c&gt;&amp;\">&lt;script&gt;alert(1)&lt;/script&gt; &amp; more</p>"
    );
}

/// The escape writes the runs between the special characters in one piece, so
/// the places around them matter: the start, the end, two in a row and a
/// character of more than one byte.
#[test]
fn escapes_at_the_edges_and_beside_characters_of_many_bytes() {
    let text = "<é&&中>\"'";
    let view = el("p").attr("title", text).child(text);
    assert_eq!(
        html(view),
        "<p title=\"&lt;é&amp;&amp;中&gt;&quot;&#39;\">&lt;é&amp;&amp;中&gt;\"'</p>"
    );
    assert_eq!(
        html(el("p").attr("title", "").child("")),
        "<p title=\"\"></p>"
    );
}

#[test]
fn a_name_that_is_not_safe_is_not_written() {
    let view = el("p")
        .attr("data-a_b:c.d@e1", "1")
        .attr("", "2")
        .attr("a b", "3")
        .attr("é", "4")
        .attr("a\"", "5")
        .child(el("x y").child("gone"))
        .child(el("ü"));
    assert_eq!(html(view), "<p data-a_b:c.d@e1=\"1\"></p>");
}

#[test]
fn void_element_has_no_end_tag() {
    let view = el("div")
        .child(el("br"))
        .child(el("input").attr("type", "text"));
    assert_eq!(html(view), "<div><br><input type=\"text\"></div>");
}

#[test]
fn boolean_attribute_is_present_or_absent() {
    let view = el("div")
        .child(el("input").attr("disabled", true))
        .child(el("input").attr("disabled", false));
    assert_eq!(html(view), "<div><input disabled><input></div>");
}

#[test]
fn a_name_that_is_not_a_name_is_dropped() {
    let view = el("div")
        .attr("on click=\"x\"", "y")
        .child(el("b><script").child("no"));
    assert_eq!(html(view), "<div></div>");
}

#[test]
fn values_become_views() {
    let view = View::Fragment(vec![
        1_i32.into_view(),
        ' '.into_view(),
        Some("yes").into_view(),
        None::<&str>.into_view(),
        vec!["a", "b"].into_view(),
        (|| 7_u8).into_view(),
    ]);
    assert_eq!(html(view), "1 yesab7");
}

#[derive(Serialize, Deserialize)]
struct Props {
    label: String,
}

fn body(props: Props) -> View {
    let (label, _) = weave_reactive::signal(props.label);
    el("b").child(label).into_view()
}

#[test]
fn island_has_a_marker_with_its_props() {
    let view = island(
        "Label",
        Props {
            label: "a<b".to_owned(),
        },
        body,
    );
    let rendered = render(el("div").child(view).into_view());
    assert_eq!(rendered.islands, 1);
    assert_eq!(
        rendered.html,
        "<div><weave-island style=\"display:contents\" data-name=\"Label\" data-props=\"{&quot;label&quot;:&quot;a&lt;b&quot;}\"><b>a&lt;b</b></weave-island></div>"
    );
}

#[test]
fn a_page_without_an_island_counts_zero() {
    assert_eq!(render(el("p").child("text").into_view()).islands, 0);
}

#[test]
fn island_is_built_from_json_or_refused() {
    let (text, scope) =
        weave_reactive::scope(|| island_from_json(r#"{"label":"x"}"#, body).map(html));
    scope.dispose();
    assert_eq!(text.as_deref(), Some("<b>x</b>"));
    assert!(island_from_json(r#"{"other":1}"#, body).is_none());
}

fn head(children: Vec<View>) -> View {
    Head(HeadProps {
        children: View::Fragment(children),
    })
}

fn document(body: View) -> View {
    el("html")
        .attr("lang", "en")
        .child(
            el("head")
                .child(el("meta").attr("charset", "utf-8"))
                .child(el("title").child("Site"))
                .child(
                    el("meta")
                        .attr("name", "description")
                        .attr("content", "site"),
                ),
        )
        .child(el("body").child(body))
        .into_view()
}

#[test]
fn head_items_go_into_the_head_element() {
    let page = el("main")
        .child(head(vec![
            el("title").child("Page").into_view(),
            el("meta")
                .attr("property", "og:title")
                .attr("content", "Page")
                .into_view(),
        ]))
        .child(el("h1").child("Page"));
    assert_eq!(
        html(document(page.into_view())),
        "<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Page</title>\
<meta name=\"description\" content=\"site\"><meta property=\"og:title\" content=\"Page\"></head>\
<body><main><h1>Page</h1></main></body></html>"
    );
}

#[test]
fn the_last_head_item_of_a_kind_wins() {
    let page = head(vec![
        el("meta")
            .attr("name", "description")
            .attr("content", "one")
            .into_view(),
        el("link")
            .attr("rel", "canonical")
            .attr("href", "/one")
            .into_view(),
        el("link")
            .attr("rel", "alternate")
            .attr("hreflang", "en")
            .attr("href", "/en")
            .into_view(),
        el("meta")
            .attr("name", "description")
            .attr("content", "two")
            .into_view(),
        el("link")
            .attr("rel", "canonical")
            .attr("href", "/two")
            .into_view(),
        el("link")
            .attr("rel", "alternate")
            .attr("hreflang", "de")
            .attr("href", "/de")
            .into_view(),
    ]);
    assert_eq!(
        html(document(page)),
        "<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Site</title>\
<meta name=\"description\" content=\"two\"><link rel=\"canonical\" href=\"/two\">\
<link rel=\"alternate\" hreflang=\"en\" href=\"/en\"><link rel=\"alternate\" hreflang=\"de\" href=\"/de\"></head>\
<body></body></html>"
    );
}

#[test]
fn html_in_head_sets_the_attributes_of_the_document() {
    let page = head(vec![
        el("html")
            .attr("lang", "zh-Hant")
            .attr("dir", "ltr")
            .into_view(),
    ]);
    let html = html(document(page));
    assert!(
        html.starts_with("<html lang=\"zh-Hant\" dir=\"ltr\"><head>"),
        "{html}"
    );
    assert_eq!(html.matches("<html").count(), 1, "{html}");
}

#[test]
fn head_without_a_head_element_writes_nothing() {
    let view = el("p").child(head(vec![el("title").child("x").into_view()]));
    assert_eq!(html(view), "<p></p>");
}

#[test]
fn render_with_head_puts_the_given_items_last() {
    let given = vec![el("title").child("Given").into_view()];
    let rendered = render_with_head(document(View::Empty), given);
    assert!(
        rendered.html.contains("<title>Given</title>"),
        "{}",
        rendered.html
    );
    assert!(!rendered.html.contains("Site"), "{}", rendered.html);
}

#[test]
fn script_text_cannot_close_the_script() {
    let data = r#"{"name":"</script><script>alert(1)</script>"}"#;
    let view = el("script").attr("type", "application/ld+json").child(data);
    assert_eq!(
        html(view),
        r#"<script type="application/ld+json">{"name":"<\/script><script>alert(1)<\/script>"}</script>"#
    );
    // A style element keeps its text as it is.
    assert_eq!(html(el("style").child("a>b{}")), "<style>a>b{}</style>");
}

#[test]
fn a_leading_line_break_in_textarea_and_pre_is_kept() {
    // Static text, a fragment that starts with an empty child, and reactive text.
    let (text, _) = weave_reactive::signal(String::from("\nb"));
    let view = el("div")
        .child(el("textarea").child("\na"))
        .child(el("pre").child(View::Fragment(vec![View::Empty, "\nc".into_view()])))
        .child(el("textarea").child(text))
        .child(el("pre").child("a\nb"))
        .child(el("textarea").child(""))
        .child(el("p").child("\nd"));
    assert_eq!(
        html(view),
        "<div><textarea>\n\na</textarea><pre>\n\nc</pre><textarea>\n\nb</textarea>\
         <pre>a\nb</pre><textarea></textarea><p>\nd</p></div>"
    );
}

#[test]
fn boolean_attributes_follow_a_signal_or_a_closure() {
    let (on, set_on) = weave_reactive::signal(true);
    let (text, _) = weave_reactive::signal(3);
    let view = el("button")
        .attr("disabled", on)
        .attr("hidden", move || !on.get())
        .attr("data-n", text);
    assert_eq!(html(view), "<button disabled data-n=\"3\"></button>");
    set_on.set(false);
    let view = el("button")
        .attr("disabled", on)
        .attr("hidden", move || !on.get());
    assert_eq!(html(view), "<button hidden></button>");
}

#[test]
fn aria_and_data_attributes_get_the_text_true_or_false() {
    for (flag, word) in [(true, "true"), (false, "false")] {
        let (signal, _) = weave_reactive::signal(flag);
        let view = el("div")
            .attr("aria-expanded", flag)
            .attr("data-open", flag)
            .attr("aria-pressed", signal)
            .attr("DATA-x", move || flag)
            .attr("draggable", flag)
            .attr("hidden", flag)
            .attr("data-text", "yes");
        let hidden = if flag { " hidden" } else { "" };
        assert_eq!(
            html(view),
            format!(
                "<div aria-expanded=\"{word}\" data-open=\"{word}\" aria-pressed=\"{word}\" \
                 DATA-x=\"{word}\" draggable=\"{word}\"{hidden} data-text=\"yes\"></div>"
            )
        );
    }
}

#[test]
fn a_leading_crlf_or_cr_in_textarea_is_kept() {
    let view = el("div")
        .child(el("textarea").child("\r\nline"))
        .child(el("textarea").child("\rline"))
        .child(el("pre").child("\r\nline"));
    assert_eq!(
        html(view),
        "<div><textarea>\n\r\nline</textarea><textarea>\n\rline</textarea>\
         <pre>\n\r\nline</pre></div>"
    );
}

#[test]
fn view_remains_send_on_server() {
    fn assert_send<T: Send>() {}
    assert_send::<View>();
}

#[test]
fn show_renders_then_or_fallback_with_comment_markers() {
    let (open, set_open) = weave_reactive::signal(true);
    let fallback_runs = Rc::new(Cell::new(0_u32));
    let fb_seen = Rc::clone(&fallback_runs);

    // Mimics `view!` macro expansion (`Into::into(...)` for props, `View::Fragment` for children).
    let view_true = Show(ShowProps {
        when: ::core::convert::Into::into(move || open.get()),
        fallback: ::core::convert::Into::into(move || {
            fb_seen.set(fb_seen.get() + 1);
            el("p").child("off")
        }),
        children: View::Fragment(vec![el("p").child("on").into_view()]),
    });
    assert_eq!(html(view_true), "<!--weave:s--><p>on</p><!--/weave:s-->");
    assert_eq!(
        fallback_runs.get(),
        0,
        "fallback factory is not called when `when` is true"
    );

    set_open.set(false);
    let fb_seen = Rc::clone(&fallback_runs);
    let view_false = Show(ShowProps {
        when: ::core::convert::Into::into(open),
        fallback: ::core::convert::Into::into(move || {
            fb_seen.set(fb_seen.get() + 1);
            el("p").child("off")
        }),
        children: View::Fragment(vec![el("p").child("on").into_view()]),
    });
    assert_eq!(html(view_false), "<!--weave:s--><p>off</p><!--/weave:s-->");
    assert_eq!(fallback_runs.get(), 1);

    // Empty `()` fallback.
    let view_empty = Show(ShowProps {
        when: ::core::convert::Into::into(false),
        fallback: ::core::convert::Into::into(()),
        children: el("p").child("hidden").into_view(),
    });
    assert_eq!(html(view_empty), "<!--weave:s--><!--/weave:s-->");
}

#[test]
fn show_helper_only_evaluates_active_branch() {
    let then_runs = Rc::new(Cell::new(0_u32));
    let fall_runs = Rc::new(Cell::new(0_u32));

    let t = Rc::clone(&then_runs);
    let f = Rc::clone(&fall_runs);
    let view = show(
        false,
        move || {
            t.set(t.get() + 1);
            el("b").child("yes")
        },
        move || {
            f.set(f.get() + 1);
            el("i").child("no")
        },
    );
    assert_eq!(html(view), "<!--weave:s--><i>no</i><!--/weave:s-->");
    assert_eq!(then_runs.get(), 0);
    assert_eq!(fall_runs.get(), 1);
}

#[test]
fn nested_show_emits_balanced_comment_markers() {
    let view = Show(ShowProps {
        when: true.into(),
        fallback: ().into(),
        children: Show(ShowProps {
            when: false.into(),
            fallback: el("span").child("inner-fallback").into(),
            children: el("span").child("inner-then").into_view(),
        }),
    });
    assert_eq!(
        html(view),
        "<!--weave:s--><!--weave:s--><span>inner-fallback</span><!--/weave:s--><!--/weave:s-->"
    );
}

#[test]
fn for_renders_keyed_items_with_comment_markers() {
    #[derive(Clone, PartialEq)]
    struct Item {
        id: u32,
        name: &'static str,
    }
    let (items, set_items) =
        weave_reactive::signal(vec![Item { id: 1, name: "a" }, Item { id: 2, name: "b" }]);

    // Mimics `view!` macro expansion (`Into::into(...)` for each prop).
    let view = el("ul").child(For(ForProps {
        each: ::core::convert::Into::into(move || items.get()),
        key: ::core::convert::Into::into(|item: &Item| item.id),
        children: ::core::convert::Into::into(|item: ReadSignal<Item>| {
            el("li").child(move || item.with(|item| item.name))
        }),
    }));
    assert_eq!(
        html(view),
        "<ul><!--weave:f--><!--weave:k:1--><li>a</li><!--/weave:k-->\
         <!--weave:k:2--><li>b</li><!--/weave:k--><!--/weave:f--></ul>"
    );

    // Direct `ReadSignal<Vec<T>>` and empty list.
    set_items.set(Vec::new());
    let empty_view = el("ul").child(For(ForProps {
        each: ::core::convert::Into::into(items),
        key: ::core::convert::Into::into(|item: &Item| item.id),
        children: ::core::convert::Into::into(|item: ReadSignal<Item>| {
            el("li").child(move || item.with(|item| item.name))
        }),
    }));
    assert_eq!(html(empty_view), "<ul><!--weave:f--><!--/weave:f--></ul>");
}

#[test]
fn for_escapes_comment_breaking_characters_in_keys() {
    let view = For(ForProps {
        each: (|| vec!["a--b-->c", "a%2Db", "a-b"]).into(),
        key: (|s: &&'static str| *s).into(),
        children: (|s: ReadSignal<&'static str>| el("span").child(s)).into(),
    });
    let out = html(view);
    assert_eq!(
        out,
        "<!--weave:f-->\
         <!--weave:k:a%2D%2Db%2D%2D%3Ec--><span>a--b--&gt;c</span><!--/weave:k-->\
         <!--weave:k:a%252Db--><span>a%2Db</span><!--/weave:k-->\
         <!--weave:k:a%2Db--><span>a-b</span><!--/weave:k-->\
         <!--/weave:f-->"
    );
}

#[test]
fn dynamic_text_boundaries_respect_islands_and_raw_text() {
    let build = |()| {
        let text = || View::Dynamic(Box::new(|| "<ok>".into()));
        el("section")
            .child(el("span").child(text()).child(text()))
            .child(el("textarea").child("a").child(text()))
            .into_view()
    };
    let plain = html(build(()));
    let hydrated = html(island("Status", (), build));
    assert!(plain.contains("<span>&lt;ok&gt;&lt;ok&gt;</span>"));
    assert!(hydrated.contains("<span>&lt;ok&gt;<!--weave:t-->&lt;ok&gt;</span>"));
    for output in [plain, hydrated] {
        assert!(output.contains("<textarea>a&lt;ok&gt;</textarea>"));
    }
}

#[test]
fn dynamic_boolean_attributes_keep_aria_state_and_omit_false_flags() {
    use weave_view::AttrValue;
    for enabled in [false, true] {
        let flag = || AttrValue::DynamicFlag(Box::new(move || enabled));
        let button = el("button")
            .attr("aria-pressed", flag())
            .attr("disabled", flag())
            .attr("title", || "A & B");
        let bare = if enabled { " disabled" } else { "" };
        assert_eq!(
            html(button),
            format!(r#"<button aria-pressed="{enabled}"{bare} title="A &amp; B"></button>"#)
        );
    }
}

#[test]
fn island_emits_text_boundary_markers_only_between_adjacent_text_nodes() {
    #[derive(Serialize, Deserialize)]
    struct CounterProps {
        initial: i32,
    }
    fn counter_island(props: CounterProps) -> View {
        let (count, _) = weave_reactive::signal(props.initial);
        let (empty, _) = weave_reactive::signal(String::new());
        el("div")
            .child(el("button").child("Count: ").child(count))
            .child(el("p").child(empty).child("after"))
            .child(el("textarea").child("a").child("b"))
            .into_view()
    }
    let rendered = render(island(
        "Counter",
        CounterProps { initial: 5 },
        counter_island,
    ));
    assert_eq!(rendered.islands, 1);
    assert_eq!(
        rendered.html,
        "<weave-island style=\"display:contents\" data-name=\"Counter\" data-props=\"{&quot;initial&quot;:5}\">\
         <div><button>Count: <!--weave:t-->5</button><p><!--weave:t-->after</p><textarea>ab</textarea></div>\
         </weave-island>"
    );
}

#[test]
fn islands_in_same_render_share_shared_signal_and_separate_renders_are_isolated() {
    #[derive(Serialize, Deserialize)]
    struct EmptyProps {}

    fn writer_island(_: EmptyProps) -> View {
        let (msg, set_msg) = weave_reactive::shared_signal("banner", || String::from("initial"));
        set_msg.set(String::from("updated-by-a"));
        el("p").child(msg).into_view()
    }

    fn reader_island(_: EmptyProps) -> View {
        let (msg, _) = weave_reactive::shared_signal("banner", || String::from("initial"));
        el("span").child(msg).into_view()
    }

    // Request 1: Writer then Reader on the same page share state.
    let page1 = el("div")
        .child(island("Writer", EmptyProps {}, writer_island))
        .child(island("Reader", EmptyProps {}, reader_island));
    let out1 = render(page1.into_view());
    assert_eq!(out1.islands, 2);
    assert!(out1.html.contains("<p>updated-by-a</p>"), "{}", out1.html);
    assert!(
        out1.html.contains("<span>updated-by-a</span>"),
        "{}",
        out1.html
    );

    // Request 2: Reader alone starts fresh (no cross-request leak).
    let page2 = el("div").child(island("Reader", EmptyProps {}, reader_island));
    let out2 = render(page2.into_view());
    assert_eq!(out2.islands, 1);
    assert!(out2.html.contains("<span>initial</span>"), "{}", out2.html);
}

#[test]
fn nested_island_renders_inline_without_nested_weave_island_wrapper() {
    #[derive(Serialize, Deserialize)]
    struct EmptyProps {}

    fn inner(_: EmptyProps) -> View {
        el("em").child("inner").into_view()
    }
    fn outer(_: EmptyProps) -> View {
        el("div")
            .child(island("Inner", EmptyProps {}, inner))
            .into_view()
    }

    let rendered = render(island("Outer", EmptyProps {}, outer));
    assert_eq!(rendered.islands, 1);
    assert_eq!(
        rendered.html,
        "<weave-island style=\"display:contents\" data-name=\"Outer\" data-props=\"{}\">\
         <div><em>inner</em></div></weave-island>"
    );
}

#[test]
fn control_flow_in_textarea_escapes_text_without_leaking_hydration_markers() {
    let list = For(ForProps {
        each: (|| vec!["<one>", "&two"]).into(),
        key: (|item: &&str| item.to_string()).into(),
        children: (|item: ReadSignal<&'static str>| item).into(),
    });
    let view = el("div")
        .child(el("textarea").child(Show(ShowProps {
            when: true.into(),
            fallback: ().into(),
            children: list,
        })))
        .child(show(true, || "outside", || "ignored"));
    assert_eq!(
        html(view),
        "<div><textarea>&lt;one&gt;&amp;two</textarea><!--weave:s-->outside<!--/weave:s--></div>"
    );
}

#[test]
fn only_executable_inline_scripts_contribute_to_the_policy() {
    let view = el("div")
        .child(el("script").attr("SRC", "/loader.js").child("ignored()"))
        .child(el("script").attr("type", "module").child("load()"))
        .child(el("script").attr("type", "application/json").child("{}"));
    let page = render(view.into_view());
    assert_eq!(page.scripts, ["load()"]);
    assert!(
        page.html
            .contains(r#"<script SRC="/loader.js">ignored()</script>"#)
    );
}

#[test]
fn empty_names_are_dropped_and_head_whitespace_keeps_its_position() {
    let view = el("html")
        .child(el("head").child(" ").child(el("title").child("old")))
        .child(el("body").attr("", "invalid").child(el("").child("bad")));
    let rendered = render_with_head(view.into_view(), vec![el("title").child("new").into_view()]);
    assert_eq!(
        rendered.html,
        "<html><head> <title>new</title></head><body></body></html>"
    );
}

#[test]
fn consecutive_server_renders_build_only_the_chosen_branch_and_escape_its_text() {
    let yes = Rc::new(Cell::new(0));
    let no = Rc::new(Cell::new(0));
    for (active, expected) in [
        (true, "&lt;open&gt;"),
        (false, "A &amp; B"),
        (true, "&lt;open&gt;"),
    ] {
        let entered = Rc::clone(&yes);
        let skipped = Rc::clone(&no);
        let view = show(
            active,
            move || {
                entered.set(entered.get() + 1);
                "<open>"
            },
            move || {
                skipped.set(skipped.get() + 1);
                "A & B"
            },
        );
        assert_eq!(
            html(view),
            format!("<!--weave:s-->{expected}<!--/weave:s-->")
        );
    }
    assert_eq!((yes.get(), no.get()), (2, 1));
}

#[test]
fn bare_islands_have_no_style_attribute() {
    let inner = island("Inner", (), |()| el("em").child("in").into_view());
    let outer = island("Outer", (), |()| el("div").into_view());
    let view = el("html")
        .child(el("head"))
        .child(el("body").child(outer).child(inner));
    let rendered = render_with_head_bare_islands(view.into_view(), Vec::new());
    assert_eq!(rendered.islands, 2);
    assert!(!rendered.html.contains("style="), "{}", rendered.html);
    assert!(
        rendered
            .html
            .contains("<weave-island data-name=\"Outer\" data-props="),
        "{}",
        rendered.html
    );
    assert_eq!(rendered.head_end, rendered.html.find("</head>"));
}

#[test]
fn a_document_without_a_head_has_no_head_end() {
    assert_eq!(render(el("p").into_view()).head_end, None);
}

/// The HTML that v0.13.0 wrote for the same list: a signal for each item must
/// not change a byte of it (ADR 0024).
#[test]
fn a_list_of_an_island_renders_the_same_bytes_as_before() {
    #[derive(Clone, PartialEq, Serialize, Deserialize)]
    struct Task {
        id: u32,
        title: String,
        tags: Vec<String>,
    }
    fn tasks(tasks: Vec<Task>) -> View {
        el("ul")
            .child(For(ForProps {
                each: (move || tasks.clone()).into(),
                key: (|task: &Task| task.id).into(),
                children: (|task: ReadSignal<Task>| {
                    let id = task.with(|task| task.id);
                    el("li")
                        .attr("data-id", id)
                        .child(el("input").attr("value", move || task.with(|t| t.title.clone())))
                        .child("#")
                        .child(move || task.with(|t| t.title.clone()))
                        .child(For(ForProps {
                            each: (move || task.with(|t| t.tags.clone())).into(),
                            key: (|tag: &String| tag.clone()).into(),
                            children: (|tag: ReadSignal<String>| el("i").child(tag)).into(),
                        }))
                })
                .into(),
            }))
            .into_view()
    }
    let list = vec![Task {
        id: 7,
        title: "a<b".to_owned(),
        tags: vec!["x".to_owned()],
    }];
    assert_eq!(
        html(island("Tasks", list, tasks)),
        "<weave-island style=\"display:contents\" data-name=\"Tasks\" data-props=\"[{&quot;id&quot;:7,&quot;title&quot;:&quot;a&lt;b&quot;,&quot;tags&quot;:[&quot;x&quot;]}]\">\
         <ul><!--weave:f--><!--weave:k:7--><li data-id=\"7\"><input value=\"a&lt;b\">#<!--weave:t-->a&lt;b\
         <!--weave:f--><!--weave:k:x--><i>x</i><!--/weave:k--><!--/weave:f--></li><!--/weave:k--><!--/weave:f--></ul></weave-island>"
    );
}

#[test]
fn an_item_function_can_be_tested_without_a_browser() {
    let item_view = |title: ReadSignal<String>| el("li").child(move || title.get());
    let (title, set_title) = signal("draft".to_owned());
    assert_eq!(html(item_view(title)), "<li>draft</li>");
    set_title.set("done".to_owned());
    assert_eq!(html(item_view(title)), "<li>done</li>");
}

/// A list whose items count their cleanups and keep the read half of their
/// signal.
fn counted_list(
    kept: Rc<Cell<Option<ReadSignal<u32>>>>,
    cleanups: weave_reactive::WriteSignal<u32>,
) -> View {
    For(ForProps {
        each: (|| vec![5u32]).into(),
        key: (|n: &u32| *n).into(),
        children: (move |n: ReadSignal<u32>| {
            kept.set(Some(n));
            on_cleanup(move || {
                // The signal is still there while the cleanups run.
                assert_eq!(n.get_untracked(), 5);
                cleanups.update(|count| *count += 1);
            });
            el("b").child(n)
        })
        .into(),
    })
}

fn gone(read: ReadSignal<u32>) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read.get_untracked())).is_err()
}

/// A page has no scope on the server, so the signal of an item must end with
/// the item. Otherwise each request leaves one behind.
#[test]
fn the_signal_of_an_item_of_a_page_ends_when_the_item_is_built() {
    let kept = Rc::default();
    let (cleanups, set_cleanups) = signal(0);
    let list = counted_list(Rc::clone(&kept), set_cleanups);
    assert_eq!(
        html(list),
        "<!--weave:f--><!--weave:k:5--><b>5</b><!--/weave:k--><!--/weave:f-->"
    );
    // A page has no scope that could run a cleanup, as before.
    assert_eq!(cleanups.get(), 0);
    assert!(gone(kept.get().expect("the item was built")));
}

/// In an island the cleanups of the items run when the island ends, after its
/// HTML is written: a cleanup cannot change what the server sends.
#[test]
fn the_cleanups_of_the_items_of_an_island_run_after_it_is_built() {
    let kept: Rc<Cell<Option<ReadSignal<u32>>>> = Rc::default();
    let (cleanups, set_cleanups) = signal(0);
    let (view, scope) = weave_reactive::scope(|| {
        el("div")
            .child(counted_list(Rc::clone(&kept), set_cleanups))
            .child(cleanups)
    });
    assert!(html(view).ends_with("<!--/weave:f-->0</div>"));
    let read = kept.get().expect("the item was built");
    assert!(!gone(read), "the signal ended before the island");
    scope.dispose();
    assert_eq!(cleanups.get(), 1);
    assert!(gone(read));
}

fn theme(content: &str, media: &str) -> View {
    let meta = el("meta")
        .attr("name", "theme-color")
        .attr("content", content.to_owned());
    if media.is_empty() {
        meta.into_view()
    } else {
        meta.attr("media", media.to_owned()).into_view()
    }
}

/// One source: what one `Head` has.
fn source(items: Vec<View>) -> View {
    View::Fragment(items)
}

/// The `<head>` of a document whose layout wrote `written` and that gets
/// `sources`, as the server does it: one source for each `Head`.
fn head_of(written: Vec<View>, sources: Vec<View>) -> String {
    let head = written
        .into_iter()
        .fold(el("head"), |head, item| head.child(item));
    let rendered = render_with_head(el("html").child(head).into_view(), sources);
    let html = rendered.html;
    let start = html.find("<head>").expect("a head") + "<head>".len();
    let end = html.find("</head>").expect("a head");
    html[start..end].to_owned()
}

fn written(content: &str, media: &str) -> String {
    let media = if media.is_empty() {
        String::new()
    } else {
        format!(" media=\"{media}\"")
    };
    format!("<meta name=\"theme-color\" content=\"{content}\"{media}>")
}

const LIGHT: &str = "(prefers-color-scheme: light)";
const DARK: &str = "(prefers-color-scheme: dark)";

#[test]
fn theme_colors_with_different_media_are_kept_in_their_order() {
    let pair = || vec![theme("#fff", LIGHT), theme("#000", DARK)];
    let expected = written("#fff", LIGHT) + &written("#000", DARK);
    // One `Head`, and the `<head>` of the layout.
    assert_eq!(head_of(Vec::new(), vec![source(pair())]), expected);
    assert_eq!(head_of(pair(), Vec::new()), expected);
    // The same from a `Head` in the view.
    let view = el("html").child(el("head")).child(Head(HeadProps {
        children: source(pair()),
    }));
    assert_eq!(html(view), format!("<html><head>{expected}</head></html>"));
}

#[test]
fn a_theme_color_without_media_stays_as_a_fallback() {
    let items = || vec![theme("#000", DARK), theme("#fff", "")];
    let expected = written("#000", DARK) + &written("#fff", "");
    assert_eq!(head_of(Vec::new(), vec![source(items())]), expected);
    assert_eq!(head_of(items(), Vec::new()), expected);
}

#[test]
fn the_same_media_twice_keeps_the_last_one() {
    let items = vec![
        theme("#111", DARK),
        theme("#222", ""),
        theme("#333", DARK),
        theme("#444", ""),
    ];
    assert_eq!(
        head_of(Vec::new(), vec![source(items)]),
        written("#333", DARK) + &written("#444", "")
    );
}

#[test]
fn a_later_source_replaces_all_theme_colors() {
    let one = || vec![theme("#111", DARK)];
    let two = || vec![theme("#222", LIGHT), theme("#333", DARK)];
    let one_html = written("#111", DARK);
    let two_html = written("#222", LIGHT) + &written("#333", DARK);
    // Over the `<head>` of the layout: one against two, and two against one.
    assert_eq!(head_of(two(), vec![source(one())]), one_html);
    assert_eq!(head_of(one(), vec![source(two())]), two_html);
    // Between two `Head`s, for example of an inner layout and of the page.
    assert_eq!(
        head_of(Vec::new(), vec![source(two()), source(one())]),
        one_html
    );
    assert_eq!(
        head_of(Vec::new(), vec![source(one()), source(two())]),
        two_html
    );
    // The last of three wins.
    assert_eq!(head_of(two(), vec![source(two()), source(one())]), one_html);
    // Also the same media: a source replaces, it does not add.
    assert_eq!(
        head_of(one(), vec![source(vec![theme("#999", "")])]),
        written("#999", "")
    );
}

#[test]
fn a_source_without_theme_color_replaces_none() {
    let layout = vec![theme("#222", LIGHT), theme("#333", DARK)];
    let title = source(vec![el("title").child("x").into_view()]);
    assert_eq!(
        head_of(layout, vec![title]),
        written("#222", LIGHT) + &written("#333", DARK) + "<title>x</title>"
    );
}

#[test]
fn the_name_of_theme_color_has_no_case() {
    let layout = vec![
        el("meta")
            .attr("name", "Theme-Color")
            .attr("content", "#222")
            .into_view(),
    ];
    assert_eq!(
        head_of(layout, vec![source(vec![theme("#111", "")])]),
        written("#111", "")
    );
}

/// The elements take the place of the first `theme-color`, as one element
/// does, and the other elements stay as before.
#[test]
fn theme_colors_stand_at_the_place_of_the_first_one() {
    let description = |content: &str| {
        el("meta")
            .attr("name", "description")
            .attr("content", content.to_owned())
            .attr("media", content.to_owned())
            .into_view()
    };
    let layout = vec![
        el("meta").attr("charset", "utf-8").into_view(),
        theme("#222", ""),
        description("a"),
        el("title").child("Site").into_view(),
    ];
    let page = source(vec![
        theme("#333", LIGHT),
        description("b"),
        theme("#444", DARK),
    ]);
    assert_eq!(
        head_of(layout, vec![page]),
        "<meta charset=\"utf-8\">".to_owned()
            + &written("#333", LIGHT)
            + &written("#444", DARK)
            // `media` counts only for `theme-color`.
            + "<meta name=\"description\" content=\"b\" media=\"b\">"
            + "<title>Site</title>"
    );
}

/// A `Head` inside a `Head` belongs to the outer one.
#[test]
fn a_head_inside_a_head_is_the_same_source() {
    let inner = Head(HeadProps {
        children: theme("#000", DARK),
    });
    let outer = source(vec![theme("#fff", LIGHT), inner]);
    assert_eq!(
        head_of(Vec::new(), vec![outer]),
        written("#fff", LIGHT) + &written("#000", DARK)
    );
}

#[test]
fn the_html_attributes_of_each_source_are_kept() {
    let sources = vec![
        source(vec![el("html").attr("lang", "de").into_view()]),
        source(vec![el("html").attr("dir", "rtl").into_view()]),
    ];
    let rendered = render_with_head(document(View::Empty), sources);
    assert!(
        rendered.html.contains("lang=\"de\" dir=\"rtl\""),
        "{}",
        rendered.html
    );
}

/// The other elements of a source do not count: its first `theme-color` still
/// replaces the earlier ones.
#[test]
fn other_elements_before_a_theme_color_do_not_keep_the_earlier_ones() {
    let layout = vec![theme("#222", LIGHT), theme("#333", DARK)];
    let page = source(vec![
        el("title").child("x").into_view(),
        theme("#111", DARK),
    ]);
    assert_eq!(
        head_of(layout, vec![page]),
        written("#111", DARK) + "<title>x</title>"
    );
}
