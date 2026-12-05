//! Render Slack Block Kit messages or Teams Adaptive Cards, then optionally deliver them.

mod brief;
mod delivery;
mod slack;
mod teams;

use std::{borrow::Borrow, future::Future};

use serde::Serialize;
use thiserror::Error;
use time::Date;

use crate::digest::{Digest, Repository};

pub use slack::{SlackDestination, SlackMessage, SlackNotifier};
pub use teams::{TeamsDestination, TeamsMessage, TeamsNotifier};

/// Rendering is deterministic for the given reporting date and requires no credentials.
pub trait Notifier {
    type Payload: Serialize;
    type Destination;

    fn render(
        &self,
        digest: &Digest<impl Borrow<Repository>>,
        date: Date,
    ) -> Result<Option<Self::Payload>, NotifyError>;
    /// Requires a Tokio runtime with I/O and time enabled. Sends the message once.
    fn send(
        &self,
        destination: &Self::Destination,
        message: &Self::Payload,
    ) -> impl Future<Output = Result<(), NotifyError>> + Send;
}

#[derive(Debug, Error)]
pub enum NotifyError {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{0} message is too large; use a smaller digest limit or fewer languages")]
    TooLarge(&'static str),
    #[error("could not encode the notification: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("notification request failed; delivery could not be confirmed")]
    Transport,
    #[error("notification endpoint returned HTTP {0}")]
    Status(u16),
    #[error("notification rate limited; retry after {0} seconds")]
    RetryAfter(u64),
    #[error("Slack rejected the message: {0}")]
    SlackRejected(String),
}

#[cfg(test)]
mod tests;
