//! Tests of the server renderer.

use serde::{Deserialize, Serialize};
use weave_view::{IntoView, View, el, island, island_from_json, render};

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
