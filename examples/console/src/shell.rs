//! All around the content of a page of the console.
//!
//! It is a function and not a layout, because it needs the request: a layout
//! gets only the page (`fn(View) -> View`), so it cannot add the base path to a
//! link or say which page is shown.

use weave::{PageRequest, View, view};

use crate::islands::feed::{Feed, FeedProps};
use crate::session::Login;

/// The path and the name of each page of the menu.
const MENU: [(&str, &str); 3] = [
    ("/", "Overview"),
    ("/reports", "Reports"),
    ("/settings", "Settings"),
];

/// The page inside the shell `console`. A click between two pages with this
/// shell replaces only `<main>`: the menu, the help and the feed stay.
///
/// Put nothing here that differs from page to page. Only `aria-current` of the
/// links follows.
pub fn console(request: &PageRequest, login: &Login, page: View) -> View {
    let links: Vec<View> = MENU
        .iter()
        .map(|&(path, name)| {
            let href = request.href(path);
            let current = if request.path() == path {
                "page"
            } else {
                "false"
            };
            view! { <li><a href=href aria-current=current>{name}</a></li> }
        })
        .collect();
    // It redirects, so the sign-in page loads as a whole, without this shell.
    // `data-weave-reload` leaves the post to the browser: the script sends one
    // form at a time, and would drop this one while another is on its way.
    let sign_out = request.href("/login");
    let user = login.user.clone();
    view! {
        <header>
            <nav aria-label="Console"><ul>{links}</ul></nav>
            <details id="help">
                <summary>"Help"</summary>
                <p>"This text stays open while you change the page."</p>
            </details>
            <Feed user={login.user.clone()}/>
            <form method="post" action=sign_out data-weave-reload=true>
                <span>"Signed in as " {user}</span>
                <button id="sign-out" type="submit" name="sign-out" value="yes">"Sign out"</button>
            </form>
        </header>
        <main data-weave-shell="console">{page}</main>
    }
}
