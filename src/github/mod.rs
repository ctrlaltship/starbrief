mod page;
mod transport;

use std::error::Error;

use futures_util::{StreamExt, TryStreamExt, stream};
use thiserror::Error;

use crate::digest::{Listing, Scope};
use page::TrendingPage;
use transport::TrendingClient;

const TRENDING_URL: &str = "https://github.com/trending";
const MAX_IN_FLIGHT: usize = 4;

#[derive(Debug, Error)]
#[error("GitHub Trending ({scope}): {reason}")]
struct PageError {
    scope: String,
    #[source]
    reason: Box<dyn Error>,
}

pub fn scan(scopes: &[Scope]) -> Result<Vec<Listing<'_>>, Box<dyn Error>> {
    scan_from(TRENDING_URL, scopes)
}

fn scan_from<'a>(endpoint: &str, scopes: &'a [Scope]) -> Result<Vec<Listing<'a>>, Box<dyn Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = TrendingClient::new(endpoint.parse()?)?;
        let parser = TrendingPage::new()?;
        let requests = stream::iter(scopes).map(|scope| load(&client, &parser, scope));
        Ok(requests.buffered(MAX_IN_FLIGHT).try_collect().await?)
    })
}

async fn load<'a>(
    client: &TrendingClient,
    parser: &TrendingPage,
    scope: &'a Scope,
) -> Result<Listing<'a>, PageError> {
    let context = |reason| PageError {
        scope: scope.label().to_owned(),
        reason,
    };
    let html = client.fetch(scope).await.map_err(|e| context(e.into()))?;
    let repositories = parser.parse(&html).map_err(|e| context(e.into()))?;
    Ok(Listing {
        scope,
        repositories,
    })
}

#[cfg(test)]
mod tests;
