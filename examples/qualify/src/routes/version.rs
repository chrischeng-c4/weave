//! `/version`: the version of the page, and a line when a newer one is there
//! (M6).

use weave::{Head, HeadProps, PageRequest, View, view};

use crate::islands::new_version::{NewVersion, NewVersionProps};
use crate::server::{VERSION_SCRIPT, VersionPage};

pub async fn page(request: PageRequest) -> View {
    let page = request.state::<VersionPage>();
    let version = page
        .and_then(|page| page.version.clone())
        .unwrap_or_else(|| "of this build".to_owned());
    // Only a test gives a script: see `Options`.
    let script = page
        .is_some_and(|page| page.script)
        .then(|| view! { <Head><script src=VERSION_SCRIPT></script></Head> });
    view! {
        {script}
        <main>
            <h1>"Version"</h1>
            <p>"This page has the version " <b id="version">{version}</b></p>
            <NewVersion/>
        </main>
    }
}
