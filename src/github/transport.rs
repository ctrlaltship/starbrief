use std::{mem, thread, time::Duration};

use curl::{
    easy::{Easy2, Handler, WriteError},
    multi::{Easy2Handle, Multi},
};
use thiserror::Error;

use crate::digest::Scope;

pub(super) const MAX_IN_FLIGHT: usize = 4;
const RETRY_DELAY: Duration = Duration::from_millis(500);
const PAGE_BYTES_LIMIT: usize = 2 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("could not configure request: {0}")]
    Setup(#[from] curl::Error),
    #[error("transfer loop failed: {0}")]
    Loop(#[from] curl::MultiError),
}

type Response = Result<String, FetchError>;

#[derive(Debug, Error)]
pub(super) enum FetchError {
    #[error("request failed: {0}")]
    Transfer(#[from] curl::Error),
    #[error("HTTP {0}")]
    Status(u32),
    #[error("page exceeded the {PAGE_BYTES_LIMIT}-byte limit")]
    TooLarge,
    #[error("page was not UTF-8")]
    Encoding,
    #[error("transfer ended without a completion result")]
    Incomplete,
}

impl FetchError {
    fn is_transient(&self) -> bool {
        match self {
            Self::Status(502 | 504) => true,
            Self::Transfer(error) => {
                error.is_couldnt_connect()
                    || error.is_operation_timedout()
                    || error.is_recv_error()
                    || error.is_partial_file()
                    || error.is_got_nothing()
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct Body {
    bytes: Vec<u8>,
    oversized: bool,
}

impl Handler for Body {
    fn write(&mut self, data: &[u8]) -> Result<usize, WriteError> {
        if data.len() > PAGE_BYTES_LIMIT - self.bytes.len() {
            self.oversized = true;
            return Ok(0);
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
}

struct Pending {
    handle: Easy2Handle<Body>,
    completion: Option<Result<(), curl::Error>>,
}

impl Pending {
    fn finish(mut self) -> Result<String, FetchError> {
        if self.handle.get_ref().oversized {
            return Err(FetchError::TooLarge);
        }
        self.completion.ok_or(FetchError::Incomplete)??;
        let status = self.handle.response_code()?;
        if status != 200 {
            return Err(FetchError::Status(status));
        }
        let bytes = mem::take(&mut self.handle.get_mut().bytes);
        String::from_utf8(bytes).map_err(|_| FetchError::Encoding)
    }
}

pub(super) struct Client<'a> {
    multi: Multi,
    endpoint: &'a str,
}

impl<'a> Client<'a> {
    pub fn new(endpoint: &'a str) -> Self {
        Self {
            multi: Multi::new(),
            endpoint,
        }
    }

    pub fn fetch(&self, scopes: &[Scope]) -> Result<Vec<Response>, TransportError> {
        let mut responses = self.transfer(scopes.iter())?;
        let failed: Vec<_> = responses
            .iter()
            .enumerate()
            .filter_map(|(index, response)| {
                response
                    .as_ref()
                    .is_err_and(|e| e.is_transient())
                    .then_some(index)
            })
            .collect();
        if failed.is_empty() {
            return Ok(responses);
        }

        thread::sleep(RETRY_DELAY);
        let retries = self.transfer(failed.iter().map(|&index| &scopes[index]))?;
        for (index, replacement) in failed.into_iter().zip(retries) {
            responses[index] = replacement;
        }
        Ok(responses)
    }

    fn transfer<'s>(
        &self,
        scopes: impl Iterator<Item = &'s Scope>,
    ) -> Result<Vec<Response>, TransportError> {
        let mut pending = scopes
            .map(|scope| self.start(scope))
            .collect::<Result<Vec<_>, _>>()?;
        while self.multi.perform()? > 0 {
            self.multi.poll(&mut [], Duration::from_secs(1))?;
        }
        self.multi.messages(|message| {
            if let Some(request) = pending
                .iter_mut()
                .find(|request| message.is_for2(&request.handle))
            {
                request.completion = message.result_for2(&request.handle);
            }
        });
        Ok(pending.into_iter().map(Pending::finish).collect())
    }

    fn start(&self, scope: &Scope) -> Result<Pending, TransportError> {
        let mut request = Easy2::new(Body::default());
        let mut url = format!("{}?since=daily", self.endpoint);
        if let Some(language) = scope.language() {
            url.push_str("&l=");
            url.push_str(&request.url_encode(language.as_bytes()));
        }
        request.url(&url)?;
        request.useragent(concat!(
            "starbrief/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/ctrlaltship/starbrief)"
        ))?;
        request.accept_encoding("")?;
        request.connect_timeout(CONNECT_TIMEOUT)?;
        request.timeout(REQUEST_TIMEOUT)?;
        let handle = self.multi.add2(request)?;
        Ok(Pending {
            handle,
            completion: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enforces_the_limit_before_appending_a_decoded_chunk() {
        let mut body = Body {
            bytes: vec![0; PAGE_BYTES_LIMIT - 1],
            oversized: false,
        };
        assert_eq!(body.write(b"x").unwrap(), 1);
        assert_eq!(body.write(b"y").unwrap(), 0);
        assert!(body.oversized);
        assert_eq!(body.bytes.len(), PAGE_BYTES_LIMIT);
    }
}
