//! Styles per component (ADR 0023): what the server sends.

use std::path::Path;

use weave::{
    App, AttrValue, Class, Csp, Head, HeadProps, PageRequest, Security, Suspense, SuspenseProps,
    View, component, island, view,
};

use super::static_export::{Temp, files};
use super::{directive, send, source_of};

weave::styles!(card, "css/card.css");
weave::styles!(panel, "css/panel.css");
weave::styles!(list, "css/list.css");
weave::styles!(late, "css/late.css");
weave::styles!(other, "css/other.css");
weave::styles!(pub(crate) bg, "css/bg.css");

/// The text of the `<style>` of `class`, as the page has it.
fn style_of(class: Class) -> String {
    let sheet = weave::render(view! { <p class=class></p> }).sheets[0];
    format!(
        "<style data-weave-css=\"{}\">{}</style>",
        sheet.id(),
        sheet.css()
    )
}

/// The id of the file of `class`.
fn id_of(class: Class) -> String {
    let name = class.to_string();
    name.rsplit('-').next().expect("a suffix").to_owned()
}

fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

#[component]
fn Card(title: String) -> View {
    view! {
        <section class=card::card><h2 class=card::card_title>{title}</h2></section>
    }
}

fn layout(page: View) -> View {
    view! { <html><head><style>"body{margin:0}"</style></head><body>{page}</body></html> }
}

fn app(page: fn() -> View) -> App {
    App::new()
        .layout(layout)
        .route("/", move |_: PageRequest| async move { page() })
}

async fn body(app: App) -> String {
    send(app, "/").await.2
}

#[test]
fn each_class_has_the_suffix_of_its_file_and_the_css_has_it_too() {
    let id = id_of(card::card);
    assert_eq!(id.len(), 8, "{id}");
    assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()), "{id}");
    assert_eq!(card::card.to_string(), format!("card-{id}"));
    assert_eq!(card::card_title.to_string(), format!("card-title-{id}"));
    assert_eq!(card::r#type.to_string(), format!("type-{id}"));
    let sheet = weave::render(view! { <p class=card::card></p> }).sheets[0];
    assert_eq!(sheet.id(), id);
    assert!(
        sheet
            .css()
            .contains(&format!(".card-{id} .card-title-{id} {{"))
    );
    assert!(sheet.css().contains(&format!(".card-{id}.type-{id} {{")));
}

#[test]
fn the_same_class_name_in_two_files_gets_two_names() {
    assert_ne!(card::card.to_string(), panel::card.to_string());
}

#[tokio::test]
async fn a_page_gets_the_files_that_it_renders_one_time_at_the_end_of_head() {
    let page = body(app(|| {
        view! { <Card title="a".to_owned()/><Card title="b".to_owned()/> }
    }))
    .await;
    let style = style_of(card::card);
    assert!(
        page.contains(&format!("<style>body{{margin:0}}</style>{style}</head>")),
        "{page}"
    );
    assert_eq!(count(&page, "data-weave-css"), 1, "{page}");
    assert_eq!(count(&page, &format!("class=\"{}\"", card::card)), 2);
}

#[tokio::test]
async fn a_page_without_the_component_gets_nothing_of_it() {
    let page = body(app(|| view! { <p>"no card"</p> })).await;
    assert!(!page.contains("data-weave-css"), "{page}");
    assert!(!page.contains("rgb(1, 2, 3)"), "{page}");
}

#[tokio::test]
async fn the_order_does_not_depend_on_the_page() {
    let one = body(app(|| {
        view! { <p class=card::card></p><p class=panel::card></p><p class=other::other></p> }
    }))
    .await;
    let two = body(app(|| {
        view! { <p class=other::other></p><p class=panel::card></p><p class=card::card></p> }
    }))
    .await;
    let head = |page: &str| page[..page.find("</head>").expect("a head")].to_owned();
    assert_eq!(head(&one), head(&two));
    assert_eq!(count(&one, "<style data-weave-css"), 3);
}

#[tokio::test]
async fn a_list_takes_classes_text_and_options() {
    let page = body(app(|| {
        let on = true;
        view! {
            <p class=[list::wide, "plain", on.then_some(list::on), (!on).then_some(list::off)]></p>
            <p class={[list::wide, list::off]}></p>
            <p class=["a", ""]></p>
        }
    }))
    .await;
    let id = id_of(list::wide);
    assert!(
        page.contains(&format!("<p class=\"wide-{id} plain on-{id}\"></p>")),
        "{page}"
    );
    assert!(page.contains(&format!("<p class=\"wide-{id} off-{id}\"></p>")));
    assert!(page.contains("<p class=\"a\"></p>"), "{page}");
    assert_eq!(count(&page, &style_of(list::wide)), 1);
}

#[tokio::test]
async fn a_closure_gives_a_class_and_loads_its_file() {
    let page = body(app(|| {
        let open = false;
        view! { <p class=move || if open { list::on } else { list::off }></p> }
    }))
    .await;
    assert!(
        page.contains(&format!("<p class=\"{}\"></p>", list::off)),
        "{page}"
    );
    assert_eq!(count(&page, &style_of(list::wide)), 1, "{page}");
}

#[tokio::test]
async fn text_made_from_a_class_does_not_load_the_file() {
    let page = body(app(|| view! { <p class=other::other.to_string()></p> })).await;
    assert!(page.contains(&other::other.to_string()), "{page}");
    assert!(!page.contains("data-weave-css"), "{page}");
}

#[tokio::test]
async fn layouts_special_pages_and_head_items_bring_their_styles() {
    fn wrapped(page: View) -> View {
        view! { <html><head></head><body class=other::other>{page}</body></html> }
    }
    let app = || {
        App::new()
            .layout(wrapped)
            .route("/", |_: PageRequest| async {
                view! { <Head><meta name="x" class=card::card/></Head><p>"a"</p> }
            })
            .route("/fail", |_: PageRequest| async {
                Err::<View, &str>("on purpose")
            })
            .not_found(|_: PageRequest| async {
                view! { <p class=panel::card></p> }
            })
            .error(|_: PageRequest| async {
                view! { <p class=list::on></p> }
            })
    };
    for (path, class) in [
        ("/", card::card),
        ("/nothing", panel::card),
        ("/fail", list::on),
    ] {
        let page = send(app(), path).await.2;
        let head = &page[..page.find("</head>").expect("a head")];
        assert!(head.contains(&style_of(class)), "{path}: {page}");
        assert!(head.contains(&style_of(other::other)), "{path}: {page}");
    }
}

#[tokio::test]
async fn without_a_head_the_styles_are_at_the_start() {
    let app = App::new().route("/", |_: PageRequest| async {
        view! { <p class=card::card>"x"</p> }
    });
    let page = body(app).await;
    let start = format!("<!DOCTYPE html>{}<p ", style_of(card::card));
    assert!(page.starts_with(&start), "{page}");
}

#[tokio::test]
async fn the_policy_allows_each_style_also_with_strict_style_attributes() {
    for csp in [Csp::new(), Csp::new().strict_style_attributes()] {
        let app = app(|| view! { <Card title="a".to_owned()/><p class=other::other></p> })
            .security(Security::new().csp(csp));
        let (_, headers, page) = send(app, "/").await;
        let policy = headers["content-security-policy"].to_str().expect("text");
        for class in [card::card, other::other] {
            let css = weave::render(view! { <p class=class></p> }).sheets[0].css();
            assert!(
                directive(policy, "style-src").contains(&source_of(css).as_str()),
                "{policy}"
            );
        }
        assert!(!directive(policy, "style-src").contains(&"'unsafe-inline'"));
        assert!(page.contains(&style_of(card::card)), "{page}");
    }
}

#[island]
fn Styled() -> View {
    view! { <p class=card::card>"island"</p> }
}

#[tokio::test]
async fn the_server_sends_the_files_of_what_an_island_rendered() {
    let app = app(|| view! { <Styled/> }).package("hello").with_islands();
    let page = body(app).await;
    assert_eq!(count(&page, &style_of(card::card)), 1, "{page}");
}

#[tokio::test]
async fn a_url_from_the_root_and_the_base_path() {
    let page = body(app(|| view! { <p class=bg::bg></p> }).base_path("/docs")).await;
    assert!(page.contains("url(/img/a.png)"), "{page}");
    assert!(page.contains(&style_of(bg::bg)), "{page}");
}

#[tokio::test]
async fn two_static_exports_are_the_same() {
    let temp = Temp::new("styles");
    for name in ["one", "two"] {
        app(|| view! { <Card title="a".to_owned()/><p class=panel::card></p> })
            .export(temp.join(name))
            .await
            .expect("the export works");
    }
    assert_eq!(files(&temp.join("one")), files(&temp.join("two")));
    assert!(temp.read("one/index.html").contains(&style_of(card::card)));
}

/// Content that is not ready at the first poll, so the page streams.
async fn later(view: View) -> View {
    tokio::task::yield_now().await;
    view
}

/// The `data-weave-css` attribute of a part: the ids and texts that it carries.
fn carried(part: &str) -> Vec<(String, String)> {
    let Some(at) = part.find(" data-weave-css=\"") else {
        return Vec::new();
    };
    let value = &part[at + " data-weave-css=\"".len()..];
    let value = &value[..value.find('"').expect("the end of the attribute")];
    let json = value
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let map: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&json).expect("JSON");
    map.into_iter().collect()
}

fn parts(page: &str) -> Vec<&str> {
    page.split("<weave-part ")
        .skip(1)
        .map(|part| &part[..=part.find("\">").expect("the end of the tag")])
        .collect()
}

fn of(class: Class) -> (String, String) {
    let css = weave::render(view! { <p class=class></p> }).sheets[0].css();
    (id_of(class), css.to_owned())
}

#[tokio::test]
async fn a_late_part_carries_the_files_that_the_answer_does_not_have() {
    let page = body(app(|| {
        view! {
            <p class=card::card></p>
            <Suspense fallback={view! { <p class=list::wide></p> }}
                content={later(view! { <p class=card::card></p><p class=list::on></p><p class=late::late></p> })}/>
        }
    }))
    .await;
    assert_eq!(parts(&page).len(), 1, "{page}");
    // `card` and `list` are in the first part already.
    assert_eq!(carried(parts(&page)[0]), [of(late::late)], "{page}");
    assert_eq!(count(&page, "<style data-weave-css"), 2, "{page}");
    assert!(page.contains(&format!("class=\"{}\"", late::late)));
}

#[tokio::test]
async fn nested_parts_and_two_parts_with_one_file_send_it_one_time() {
    let page = body(app(|| {
        let inner = view! {
            <p class=late::late></p>
            <Suspense fallback="…" content={later(view! { <p class=late::quote></p><p class=other::other></p> })}/>
        };
        view! {
            <Suspense fallback="…" content={later(inner)}/>
            <Suspense fallback="…" content={later(view! { <p class=panel::card></p> })}/>
            <Suspense fallback="…" content={later(view! { <p class=panel::card></p> })}/>
        }
    }))
    .await;
    let mut all: Vec<_> = parts(&page).into_iter().flat_map(carried).collect();
    all.sort();
    let mut expected = vec![of(late::late), of(other::other), of(panel::card)];
    expected.sort();
    assert_eq!(all, expected, "{page}");
}

#[tokio::test]
async fn an_error_view_of_a_late_part_carries_its_styles() {
    async fn fails() -> Result<View, &'static str> {
        tokio::task::yield_now().await;
        Err("on purpose")
    }
    let page = body(app(|| {
        view! { <Suspense fallback="…" content={fails()} error={view! { <p class=other::other></p> }}/> }
    }))
    .await;
    assert_eq!(carried(parts(&page)[0]), [of(other::other)], "{page}");
}

#[tokio::test]
async fn a_part_that_panics_while_it_is_written_leaves_no_styles_behind() {
    let page = body(app(|| {
        let bad = AttrValue::Dynamic(Box::new(|| panic!("on purpose")));
        let content = view! { <p class=late::late></p><p data-x=bad></p> };
        view! { <Suspense fallback="…" content={later(content)} error={view! { <p class=other::other></p> }}/> }
    }))
    .await;
    assert_eq!(carried(parts(&page)[0]), [of(other::other)], "{page}");
}

#[tokio::test]
async fn a_part_without_styles_has_no_attribute() {
    let page = body(app(|| {
        view! { <Suspense fallback="…" content={later(view! { <p>"x"</p> })}/> }
    }))
    .await;
    assert!(!parts(&page)[0].contains("data-weave-css"), "{page}");
}

#[test]
fn cargo_builds_again_when_a_css_file_changes() {
    // The list of the files that the compiler read for this test program.
    let program = std::env::current_exe().expect("the test program");
    let list = std::fs::read_to_string(program.with_extension("d")).expect("the dep-info file");
    for file in ["card.css", "panel.css", "late.css"] {
        let file = Path::new("css").join(file);
        assert!(list.contains(file.to_str().expect("UTF-8")), "{list}");
    }
}

#[tokio::test]
async fn a_list_takes_strings_and_lists_and_a_closure_can_give_one() {
    let page = body(app(|| {
        let more = weave::ClassList::new()
            .with(list::on)
            .with(String::from("s"));
        view! {
            <p class=[list::wide, more.clone()]></p>
            <span class=move || weave::ClassList::new().with(other::other).with("c")></span>
        }
    }))
    .await;
    let id = id_of(list::wide);
    assert!(
        page.contains(&format!("<p class=\"wide-{id} on-{id} s\"></p>")),
        "{page}"
    );
    assert!(
        page.contains(&format!("<span class=\"{} c\"></span>", other::other)),
        "{page}"
    );
    assert!(page.contains(&style_of(other::other)), "{page}");
}
