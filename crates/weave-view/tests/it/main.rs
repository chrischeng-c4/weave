//! Tests of the server renderer.

use serde::{Deserialize, Serialize};
use weave_view::{
    Head, HeadProps, IntoView, View, el, island, island_from_json, render, render_with_head,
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
