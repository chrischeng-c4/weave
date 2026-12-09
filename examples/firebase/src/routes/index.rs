//! `/`: a page with the island that calls the protected route.

use weave::{PageRequest, View, view};

use crate::islands::ping::{Ping, PingProps};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Firebase"</h1>
        <p>"This page loads Google Analytics and App Check."</p>
        <p>"The button sends a request to /api/ping with the App Check token."</p>
        <Ping start="Not sent."/>
    }
}
