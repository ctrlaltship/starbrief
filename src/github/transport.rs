use std::time::Duration;

use reqwest::{Client, StatusCode, Url};
use thiserror::Error;

use crate::digest::Scope;

const PAGE_BYTES_LIMIT: usize = 2 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RETRY_DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Error)]
pub(super) enum FetchError {
    #[error("request failed: {0}")]
    Transfer(#[from] reqwest::Error),
    #[error("HTTP {0}")]
    Status(StatusCode),
    #[error("page exceeded the {PAGE_BYTES_LIMIT}-byte limit")]
    TooLarge,
    #[error("page was not UTF-8")]
    Encoding,
}

impl FetchError {
    fn is_transient(&self) -> bool {
        match self {
            Self::Transfer(error) => error.is_timeout() || error.is_body() || error.is_decode(),
            Self::Status(StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT) => true,
            _ => false,
        }
    }
}

pub(super) struct TrendingClient {
    http: Client,
    endpoint: Url,
}

impl TrendingClient {
    pub fn new(endpoint: Url) -> Result<Self, reqwest::Error> {
        let http = Client::builder()
            .user_agent(concat!(
                "starbrief/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/ctrlaltship/starbrief)"
            ))
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()?;
        Ok(Self { http, endpoint })
    }

    pub async fn fetch(&self, scope: &Scope) -> Result<String, FetchError> {
        let mut url = self.endpoint.clone();
        url.query_pairs_mut().append_pair("since", "daily");
        if let Some(language) = scope.language() {
            url.query_pairs_mut().append_pair("l", language);
        }
        match self.get(url.clone()).await {
            Err(error) if error.is_transient() => {
                tokio::time::sleep(RETRY_DELAY).await;
                self.get(url).await
            }
            result => result,
        }
    }

    async fn get(&self, url: Url) -> Result<String, FetchError> {
        let mut response = self.http.get(url).send().await?;
        if response.status() != StatusCode::OK {
            return Err(FetchError::Status(response.status()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            append_chunk(&mut bytes, &chunk)?;
        }
        String::from_utf8(bytes).map_err(|_| FetchError::Encoding)
    }
}

fn append_chunk(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), FetchError> {
    if chunk.len() > PAGE_BYTES_LIMIT - body.len() {
        return Err(FetchError::TooLarge);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enforces_the_limit_before_appending_a_decoded_chunk() {
        let mut body = vec![0; PAGE_BYTES_LIMIT - 1];
        append_chunk(&mut body, b"x").unwrap();
        assert!(matches!(
            append_chunk(&mut body, b"y"),
            Err(FetchError::TooLarge)
        ));
        assert_eq!(body.len(), PAGE_BYTES_LIMIT);
    }
}
