//! The macros of weave. Use them through the `weave` crate; the code they
//! write names `::weave`.

mod component;
mod server;
mod styles;
mod view;

use proc_macro::TokenStream;

/// Writes a view with an HTML-like syntax.
///
/// ```ignore
/// view! {
///     <p class="note">"Hello, " {name}</p>
///     <Counter initial=3/>
/// }
/// ```
///
/// - A lowercase tag is an HTML element. A tag that starts with an uppercase
///   letter is a component or an island.
/// - Text is a string literal. `{expr}` inserts any value that implements `IntoView`.
/// - `on:click=handler` adds an event listener. It runs only in the browser.
#[proc_macro]
pub fn view(input: TokenStream) -> TokenStream {
    view::expand(input.into())
        .unwrap_or_else(view::error)
        .into()
}

/// Makes a function a component: `fn Card(title: String) -> View` can be
/// written as `<Card title="…"/>` in `view!`.
///
/// The macro writes a struct `CardProps` with one field for each argument.
/// An argument with the name `children` receives the content of the tag.
#[proc_macro_attribute]
pub fn component(_args: TokenStream, input: TokenStream) -> TokenStream {
    component::expand(input.into(), component::Kind::Component)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Makes a function an island: the server renders it, and the browser runs it
/// again to attach events and signals.
///
/// The arguments go to the browser as JSON, so each type must implement
/// `Serialize` and `Deserialize`.
#[proc_macro_attribute]
pub fn island(_args: TokenStream, input: TokenStream) -> TokenStream {
    component::expand(input.into(), component::Kind::Island)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Reads the CSS file of a component: `styles!(style, "card.css")`, with the
/// path from the folder of the source file. It makes the module `style` with a
/// `weave::Class` for each class of the file. A page that renders one of them
/// gets the file. See ADR 0023.
#[proc_macro]
pub fn styles(input: TokenStream) -> TokenStream {
    let source = proc_macro::Span::call_site().local_file();
    styles::expand(input.into(), source)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Exposes an `async fn` as an HTTP POST server function (`/_weave/fn/<name>`
/// by default, or `#[server(path = "...")]`).
///
/// Under `ssr`, the function body runs on the server and a [`weave::ServerFnRoute`]
/// descriptor is generated. Under `hydrate` (`wasm32`), the function expands to a
/// `fetch` call that sends JSON arguments with `credentials: "same-origin"`.
#[proc_macro_attribute]
pub fn server(args: TokenStream, input: TokenStream) -> TokenStream {
    server::expand(args.into(), input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
