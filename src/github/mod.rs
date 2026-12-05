mod page;
mod transport;

use thiserror::Error;

use crate::digest::{Listing, Scope};
use page::TrendingPage;
use transport::{Client, MAX_IN_FLIGHT, TransportError};

const TRENDING_URL: &str = "https://github.com/trending";

#[derive(Debug, Error)]
pub enum ScanError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("{0}")]
    Layout(String),
    #[error("GitHub Trending ({scope}): {reason}")]
    Page { scope: String, reason: String },
}

pub fn scan(scopes: &[Scope]) -> Result<Vec<Listing<'_>>, ScanError> {
    scan_from(TRENDING_URL, scopes)
}

fn scan_from<'a>(endpoint: &str, scopes: &'a [Scope]) -> Result<Vec<Listing<'a>>, ScanError> {
    let parser = TrendingPage::new().map_err(ScanError::Layout)?;
    let client = Client::new(endpoint);
    let mut listings = Vec::with_capacity(scopes.len());
    for batch in scopes.chunks(MAX_IN_FLIGHT) {
        let responses = client.fetch(batch)?;
        for (scope, response) in batch.iter().zip(responses) {
            let html = response.map_err(|e| page_error(scope, e))?;
            let repositories = parser.parse(&html).map_err(|e| page_error(scope, e))?;
            listings.push(Listing {
                scope,
                repositories,
            });
        }
    }
    Ok(listings)
}

fn page_error(scope: &Scope, error: impl std::fmt::Display) -> ScanError {
    ScanError::Page {
        scope: scope.label().to_owned(),
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests;
