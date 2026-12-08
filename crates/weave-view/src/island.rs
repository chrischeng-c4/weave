//! Islands: components that the server renders and the browser runs again.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::view::View;

#[cfg(not(target_arch = "wasm32"))]
type Body = Box<dyn FnOnce() -> View + Send>;
#[cfg(target_arch = "wasm32")]
type Body = Box<dyn FnOnce() -> View>;

/// An island that is not rendered yet.
///
/// The renderer runs `body` when it reaches the node, inside a reactive scope.
/// That keeps signals out of the `async fn` that builds the page.
pub struct Island {
    pub(crate) name: &'static str,
    pub(crate) props: String,
    pub(crate) body: Body,
}

/// One row of the island table of an app: the name and the function that
/// builds the island from the JSON of its props.
pub struct IslandEntry {
    /// The name in the `data-name` attribute.
    pub name: &'static str,
    /// Builds the view. Returns `None` when the JSON does not fit the props.
    pub build: fn(&str) -> Option<View>,
}

/// Makes the island node for the server. `#[island]` expands to a call of this function.
///
/// If the props cannot be written as JSON, the island is still rendered, but
/// the browser cannot read its props and leaves the server HTML as it is.
#[cfg(not(target_arch = "wasm32"))]
pub fn island<P>(name: &'static str, props: P, body: fn(P) -> View) -> View
where
    P: Serialize + Send + 'static,
{
    let json = serde_json::to_string(&props).unwrap_or_default();
    View::Island(Island {
        name,
        props: json,
        body: Box::new(move || body(props)),
    })
}

/// In the browser an island inside an island is a plain component.
#[cfg(target_arch = "wasm32")]
pub fn island<P>(_name: &'static str, props: P, body: fn(P) -> View) -> View
where
    P: Serialize + 'static,
{
    body(props)
}

/// Builds an island from the JSON of its props. The island table uses it.
pub fn island_from_json<P: DeserializeOwned>(json: &str, body: fn(P) -> View) -> Option<View> {
    serde_json::from_str(json).ok().map(body)
}
