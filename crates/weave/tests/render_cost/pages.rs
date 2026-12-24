//! The pages that the benchmark and its tests measure. Both
//! `tests/render_cost/main.rs` and `benches/render_cost.rs` include this file.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, Head, HeadProps, Suspense, SuspenseProps, View, island, view};
use weave_surface::{
    ButtonAction, ButtonOptions, CardContent, CardKind, CardOptions, SubmitAction, TableColumn,
    TableOptions, TableRow, TextFieldOptions, button, card, table, text_field,
};

type Build = fn() -> View;

/// Each page: its name, its path and the function that builds its view.
pub const PAGES: [(&str, &str, Build); 5] = [
    ("small", "/small", small),
    ("table", "/table", big_table),
    ("islands", "/islands", islands),
    ("suspense", "/suspense", suspense),
    ("surface", "/surface", surface),
];

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <link rel="stylesheet" href="/style.css"/>
            </head>
            <body>
                <header class="bar">
                    <nav aria-label="Main">
                        <a class="bar-link" href="/">"Home"</a>
                        <a class="bar-link" href="/orders">"Orders"</a>
                        <a class="bar-link" href="/settings">"Settings"</a>
                    </nav>
                </header>
                <main class="content">{page}</main>
            </body>
        </html>
    }
}

/// A small static page.
fn small() -> View {
    view! {
        <Head><title>"About"</title></Head>
        <article class="about">
            <h1 class="title">"About this app"</h1>
            <p>"It keeps orders & their <history> in one place."</p>
            <ul class="facts">
                <li data-kind="one">"Fast to start"</li>
                <li data-kind="two">"Works without JavaScript"</li>
                <li data-kind="three">"One binary to deploy"</li>
            </ul>
        </article>
    }
}

/// A table with 1,000 rows: text and attributes, static and built.
fn big_table() -> View {
    let rows: Vec<View> = (0..1000_u32)
        .map(|row| {
            let link = format!("/orders/{row}");
            let customer = format!("Customer {row} & Sons");
            view! {
                <tr class="row" data-id=row>
                    <td class="cell number">{row}</td>
                    <td class="cell"><a class="link" href=link>{customer}</a></td>
                    <td class="cell">"Shipped"</td>
                    <td class="cell amount" aria-label="Amount">{row * 7}</td>
                </tr>
            }
        })
        .collect();
    view! {
        <Head><title>"Orders"</title></Head>
        <table class="orders">
            <thead>
                <tr><th scope="col">"No."</th><th scope="col">"Customer"</th>
                    <th scope="col">"State"</th><th scope="col">"Amount"</th></tr>
            </thead>
            <tbody>{rows}</tbody>
        </table>
    }
}

#[island]
fn Stepper(label: String, start: u32, tags: Vec<String>) -> View {
    view! {
        <div class="stepper">
            <span class="name">{label}</span>
            <button type="button" class="step" aria-label="Add one">"+"</button>
            <output>{start}</output>
            <small>{tags.join(", ")}</small>
        </div>
    }
}

/// A page with 50 islands with props.
fn islands() -> View {
    let steppers: Vec<View> = (0..50_u32)
        .map(|index| {
            let label = format!("Item \"{index}\"");
            let tags = vec!["new".to_owned(), "a<b".to_owned()];
            view! { <Stepper label=label start=index tags=tags/> }
        })
        .collect();
    view! {
        <Head><title>"Cart"</title></Head>
        <section class="cart">{steppers}</section>
    }
}

fn list(part: u32) -> View {
    let items: Vec<View> = (0..20_u32)
        .map(|item| view! { <li class="item">"Part " {part} ", item " {item}</li> })
        .collect();
    view! { <ul class="part">{items}</ul> }
}

async fn ready(part: u32) -> View {
    list(part)
}

/// Waits one time, so the page streams this part.
async fn late(part: u32) -> View {
    tokio::task::yield_now().await;
    list(part)
}

/// A page with five parts that are ready at once and five that stream.
fn suspense() -> View {
    let now: Vec<View> = (0..5)
        .map(|part| view! { <Suspense fallback="Loading" content={ready(part)}/> })
        .collect();
    let later: Vec<View> = (5..10)
        .map(|part| view! { <Suspense fallback="Loading" content={late(part)}/> })
        .collect();
    view! {
        <Head><title>"Report"</title></Head>
        {now}
        {later}
    }
}

/// A page with components of `weave-surface`: 20 cards with a field and a
/// button, and a table with 100 rows.
fn surface() -> View {
    let cards: Vec<View> = (0..20_u32)
        .map(|index| {
            let id = format!("card-{index}");
            let field = format!("name-{index}");
            let send = format!("send-{index}");
            let body = view! {
                <form method="post">
                    {text_field(TextFieldOptions::new(&field, "name", "Name").value("Ada"))}
                    {button(ButtonOptions::new(
                        &send,
                        "Save",
                        ButtonAction::Submit(SubmitAction::new()),
                    ))}
                </form>
            };
            view! {
                {card(
                    CardOptions::new(&id).kind(CardKind::Outlined).heading_level(2),
                    CardContent::new().title("Profile").body(body),
                )}
            }
        })
        .collect();
    let mut options = TableOptions::new("services", "Services")
        .column(TableColumn::new("service", "Service"))
        .column(TableColumn::new("status", "Status"));
    let ids: Vec<String> = (0..100).map(|row| format!("service-{row}")).collect();
    for id in &ids {
        options = options.row(TableRow::new(
            id,
            [view! { {id.clone()} }, view! { "Healthy" }],
        ));
    }
    view! {
        <Head><title>"Console"</title></Head>
        {cards}
        {table(options)}
    }
}

/// The router with all pages.
pub fn router() -> Router {
    let mut app = App::new().package("bench").with_islands().layout(layout);
    for (_, path, build) in PAGES {
        app = app.route(path, move |_| async move { build() });
    }
    app.into_router()
}

/// The body of one GET of `path`, all parts.
pub async fn get(router: Router, path: &str) -> Vec<u8> {
    let request = Request::builder()
        .uri(path)
        .body(Body::empty())
        .expect("the request is valid");
    let response = router.oneshot(request).await.expect("the router answers");
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes()
        .into()
}
