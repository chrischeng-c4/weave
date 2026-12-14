//! `/v04`: exercises true hydration, `<Show>`, keyed `<For>`, and cross-island `shared_signal`.

use weave::{PageRequest, View, view};

use crate::islands::v04_lab::{
    HydrateLab, HydrateLabProps, SharedReceiver, SharedReceiverProps, SharedSender,
    SharedSenderProps,
};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"v0.4 Lab"</h1>
        <HydrateLab/>
        <SharedSender/>
        <SharedReceiver/>
    }
}
