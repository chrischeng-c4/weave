//! The pages of the benchmark: their bytes stay the same, and their
//! allocations stay below a limit. See `docs/operations/render-cost.md`.

mod counter;
mod pages;

use std::borrow::Cow;

use sha2::{Digest, Sha256};
use weave::{View, view};

/// Each page: its name, the length of its answer and the SHA-256 of it.
const ANSWERS: [(&str, usize, &str); 5] = [
    (
        "small",
        724,
        "3969fce525c36a5f795c6d3ef0da1782fa96dac57e165ea336a21d40ec6d8dea",
    ),
    (
        "table",
        233009,
        "5b6487471ac31fcf961143a2853ab1082bf10d82ef4c780ed02e6c6436baecf7",
    ),
    (
        "islands",
        19988,
        "268ea34d4ec49ca415950947432389bd1020c9496e9257795397adb153878e2c",
    ),
    (
        "suspense",
        18256,
        "be65540d79d6597cebd57caf37fb1e7bf3512e88e6cc1b11aea3ac1c7cc43692",
    ),
    (
        "surface",
        41366,
        "8a30e784d3bdd32b1878120e9c1533c0f1c80aa3122c41622a0bad09a4afa354",
    ),
];

/// Replaces the part of each `<Suspense>` ID that is different in each answer.
fn without_ids(html: &str) -> String {
    const ID: &str = "data-weave-id=\"";
    let mut pieces = html.split(ID);
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        out.push_str(ID);
        // `<answer>-<number>`: the script of the parts has no `-` before `"`.
        match piece.split_once('-') {
            Some((answer, rest)) if answer.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
                out.push_str("X-");
                out.push_str(rest);
            }
            _ => out.push_str(piece),
        }
    }
    out
}

#[tokio::test]
async fn the_answers_are_byte_for_byte_the_same() {
    let router = pages::router();
    let mut actual = Vec::new();
    for (name, path, _) in pages::PAGES {
        let body = pages::get(router.clone(), path).await;
        let html = without_ids(std::str::from_utf8(&body).expect("UTF-8"));
        if let Some(folder) = std::env::var_os("WRITE_PAGES") {
            let file = std::path::Path::new(&folder).join(format!("{name}.html"));
            std::fs::write(file, &html).expect("the page can be written");
        }
        let hash: String = Sha256::digest(html.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        actual.push((name, html.len(), hash));
    }
    let expected: Vec<_> = ANSWERS
        .iter()
        .map(|(name, length, hash)| (*name, *length, (*hash).to_owned()))
        .collect();
    assert_eq!(actual, expected);
}

/// The most allocations of one GET of each page, in a test build. Each limit
/// has room, so that a small change passes.
const LIMITS: [(&str, u64); 5] = [
    ("small", 160),
    ("table", 24_000),
    ("islands", 1_300),
    ("suspense", 1_600),
    ("surface", 5_000),
];

#[test]
fn the_allocations_stay_below_the_limits() {
    // One runtime thread, the thread of this test: the count is of this thread.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    let router = pages::router();
    let mut over = Vec::new();
    for ((name, path, _), (limited, limit)) in pages::PAGES.into_iter().zip(LIMITS) {
        assert_eq!(name, limited);
        let request = || runtime.block_on(pages::get(router.clone(), path));
        // The first request makes what the process keeps.
        request();
        let (cost, _body) = counter::count(request);
        println!(
            "{name}: {} allocations, {} bytes",
            cost.allocations, cost.bytes
        );
        if cost.allocations > limit {
            over.push((name, cost.allocations, limit));
        }
    }
    assert_eq!(over, [], "(page, allocations, limit)");
}

/// A string literal of `view!` lives as long as the program, so the view
/// borrows it.
#[test]
fn view_literals_are_not_copied() {
    let (cost, _view) = counter::count(|| view! { <p class="note">"text"</p> });
    // The list of attributes and the list of children.
    assert_eq!(cost.allocations, 2);
    assert!(matches!(
        view! { "text" },
        View::Text(Cow::Borrowed("text"))
    ));
}

/// The tests run on several threads at the same time. The end of one count must
/// not stop another one.
#[test]
fn a_count_that_ends_does_not_stop_another() {
    let (outer, _) = counter::count(|| {
        counter::count(|| ());
        std::hint::black_box(Box::new(1_u8));
    });
    assert_eq!(outer.allocations, 1);
}
