use std::borrow::Borrow;

use reqwest::{
    Url,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::Serialize;
use serde_json::{Value, json};
use time::Date;

use super::{
    Notifier, NotifyError,
    brief::{Brief, ScopeBrief},
    delivery,
};
use crate::digest::{Digest, Repository};

const MAX_CARD_BYTES: usize = 28_000;

pub struct TeamsNotifier;

pub struct TeamsDestination {
    webhook: Url,
    authorization: Option<HeaderValue>,
}

impl TeamsDestination {
    /// Omit the token for a workflow using the Anyone trigger mode.
    pub fn new(webhook: &str, token: Option<&str>) -> Result<Self, NotifyError> {
        let invalid = || NotifyError::Invalid("expected an HTTPS Teams workflow URL");
        let webhook = Url::parse(webhook).map_err(|_| invalid())?;
        if webhook.scheme() != "https"
            || webhook.host().is_none()
            || !webhook.username().is_empty()
            || webhook.password().is_some()
            || webhook.fragment().is_some()
        {
            return Err(invalid());
        }
        Ok(Self {
            webhook,
            authorization: token.map(delivery::bearer).transpose()?,
        })
    }
}

/// Teams Workflows message containing a single Adaptive Card.
#[derive(Serialize)]
#[serde(transparent)]
pub struct TeamsMessage(Value);

impl Notifier for TeamsNotifier {
    type Payload = TeamsMessage;
    type Destination = TeamsDestination;

    fn render(
        &self,
        digest: &Digest<impl Borrow<Repository>>,
        date: Date,
    ) -> Result<Option<TeamsMessage>, NotifyError> {
        let brief = Brief::from_digest(digest, date)?;
        if brief.scopes.is_empty() {
            return Ok(None);
        }
        let mut body = vec![
            json!({"type":"TextBlock","text":"GitHub Trending","size":"Large","weight":"Bolder","wrap":true}),
        ];
        for scope in brief.scopes {
            append_scope(&mut body, scope);
        }
        let message = TeamsMessage(json!({"type":"message","attachments":[{
            "contentType":"application/vnd.microsoft.card.adaptive","contentUrl":null,
            "content":{"type":"AdaptiveCard","version":"1.2","$schema":"http://adaptivecards.io/schemas/adaptive-card.json","body":body}
        }]}));
        if serde_json::to_vec(&message)?.len() > MAX_CARD_BYTES {
            return Err(NotifyError::TooLarge("Teams"));
        }
        Ok(Some(message))
    }

    async fn send(
        &self,
        destination: &TeamsDestination,
        message: &TeamsMessage,
    ) -> Result<(), NotifyError> {
        send_to(
            &destination.webhook,
            destination.authorization.as_ref(),
            message,
        )
        .await
    }
}

fn append_scope(body: &mut Vec<Value>, scope: ScopeBrief<'_>) {
    body.push(rich_text([
        json!({"type":"TextRun","text":scope.context,"isSubtle":true}),
    ]));
    for list in scope.rankings {
        body.push(json!({"type":"TextBlock","text":list.heading,"weight":"Bolder","wrap":true,"separator":true}));
        for (index, entry) in list.entries.into_iter().enumerate() {
            body.push(rich_text([
                text_run(format!("{}. ", index + 1)),
                link_run(entry.name, entry.url),
                text_run(format!("  ·  {}", entry.gain)),
            ]));
            if let Some(excerpt) = entry.excerpt {
                body.push(rich_text([text_run(excerpt)]));
            }
        }
    }
    body.push(rich_text([link_run(
        &scope.source_label,
        &scope.source_url,
    )]));
}

fn rich_text<const N: usize>(inlines: [Value; N]) -> Value {
    json!({"type":"RichTextBlock","spacing":"Small","inlines":inlines.as_slice()})
}

fn text_run(text: String) -> Value {
    json!({"type":"TextRun","text":text})
}

fn link_run(text: &str, url: &str) -> Value {
    json!({"type":"TextRun","text":text,"color":"Accent","selectAction":{"type":"Action.OpenUrl","url":url}})
}

pub(super) async fn send_to(
    webhook: &Url,
    authorization: Option<&HeaderValue>,
    message: &TeamsMessage,
) -> Result<(), NotifyError> {
    let mut request = delivery::client()?.post(webhook.clone());
    if let Some(header) = authorization {
        request = request.header(AUTHORIZATION, header.clone());
    }
    delivery::post(request, message).await?;
    Ok(())
}
