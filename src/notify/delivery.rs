use std::time::Duration;

use reqwest::{
    Client, RequestBuilder, Response, StatusCode,
    header::{CONTENT_TYPE, HeaderValue, RETRY_AFTER},
};
use serde::Serialize;

use super::NotifyError;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REPLY_BYTES: usize = 256 * 1024;

pub(super) fn client() -> Result<Client, NotifyError> {
    Client::builder()
        .user_agent(concat!("starbrief/", env!("CARGO_PKG_VERSION")))
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| NotifyError::Transport)
}

pub(super) fn bearer(token: &str) -> Result<HeaderValue, NotifyError> {
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(NotifyError::Invalid("invalid bearer credential"));
    }
    let mut header = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|_| NotifyError::Invalid("invalid bearer credential"))?;
    header.set_sensitive(true);
    Ok(header)
}

pub(super) async fn post(
    request: RequestBuilder,
    body: &impl Serialize,
) -> Result<Response, NotifyError> {
    let response = request
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .body(serde_json::to_vec(body)?)
        .send()
        .await
        .map_err(|_| NotifyError::Transport)?;
    if response.status().is_success() {
        return Ok(response);
    }
    if response.status() == StatusCode::TOO_MANY_REQUESTS
        && let Some(seconds) = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok())
    {
        return Err(NotifyError::RetryAfter(seconds));
    }
    Err(NotifyError::Status(response.status().as_u16()))
}

pub(super) async fn reply_bytes(mut response: Response) -> Result<Vec<u8>, NotifyError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NotifyError::Transport)? {
        if chunk.len() > MAX_REPLY_BYTES - body.len() {
            return Err(NotifyError::Invalid("Slack reply exceeded the size limit"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
