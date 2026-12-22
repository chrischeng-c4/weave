//! A server function for the browser tests of its abort (ADR 0028, decision 54).

use weave::{ServerFnError, server};

/// Gives the double of `number`.
#[server]
pub async fn double(number: u32) -> Result<u32, ServerFnError> {
    number
        .checked_mul(2)
        .ok_or_else(|| ServerFnError::unprocessable("too large"))
}
