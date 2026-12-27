//! One command of WebDriver: one request on a connection of its own.

use std::time::Duration;

use hyper::header::{CONTENT_TYPE, HOST};
use hyper::{Request, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::TcpStream;

/// The largest answer of a command, for example a whole page.
const MOST: usize = 16 * 1024 * 1024;

/// The `value` of the answer. An error of WebDriver, an answer that is none and
/// no answer in time are errors, and each names the command.
pub(super) async fn command(
    driver: &str,
    method: &str,
    path: &str,
    body: &Value,
    limit: Duration,
) -> Result<Value, String> {
    let failed = |problem: String| format!("`{method} {path}` of the driver: {problem}");
    match tokio::time::timeout(limit, exchange(driver, method, path, body)).await {
        Ok(answer) => answer.map_err(failed),
        Err(_) => Err(failed(format!("no answer within {limit:?}"))),
    }
}

async fn exchange(driver: &str, method: &str, path: &str, body: &Value) -> Result<Value, String> {
    let stream = TcpStream::connect(driver)
        .await
        .map_err(|error| format!("cannot connect to {driver}: {error}"))?;
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|error| error.to_string())?;
    let connection = tokio::spawn(connection);
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(HOST, driver)
        .header(CONTENT_TYPE, "application/json")
        .body(body)
        .map_err(|error| error.to_string())?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|error| error.to_string())?;
    let status = response.status();
    let body = axum::body::to_bytes(axum::body::Body::new(response.into_body()), MOST)
        .await
        .map_err(|error| error.to_string())?;
    connection.abort();
    let answer: Option<Value> = serde_json::from_slice(&body).ok();
    let value = answer.as_ref().and_then(|answer| answer.get("value"));
    match value {
        Some(value) if status.is_success() => Ok(value.clone()),
        Some(value) if value["error"].is_string() => Err(format!(
            "{}: {}",
            value["error"].as_str().unwrap_or_default(),
            value["message"].as_str().unwrap_or_default()
        )),
        _ => Err(format!(
            "no answer of WebDriver, status {status}: {}",
            String::from_utf8_lossy(&body)
        )),
    }
}
