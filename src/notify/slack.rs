use std::borrow::Borrow;

use reqwest::header::{AUTHORIZATION, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::Date;

use super::{
    Notifier, NotifyError,
    brief::{Brief, RankedList, ScopeBrief},
    delivery,
};
use crate::digest::{Digest, Repository};

const POST_MESSAGE: &str = "https://slack.com/api/chat.postMessage";
const MAX_BLOCKS: usize = 50;
const MAX_FALLBACK_CHARS: usize = 40_000;

pub struct SlackNotifier;

pub struct SlackDestination {
    channel: String,
    authorization: HeaderValue,
}

impl SlackDestination {
    pub fn new(channel: &str, token: &str) -> Result<Self, NotifyError> {
        if channel.len() < 2
            || !channel.starts_with(['C', 'G', 'D'])
            || !channel
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(NotifyError::Invalid("expected a Slack channel ID"));
        }
        Ok(Self {
            channel: channel.to_owned(),
            authorization: delivery::bearer(token)?,
        })
    }
}

/// Content-only chat.postMessage payload. The sending job supplies the channel.
#[derive(Serialize)]
pub struct SlackMessage {
    text: String,
    mrkdwn: bool,
    unfurl_links: bool,
    unfurl_media: bool,
    blocks: Vec<Value>,
}

impl Notifier for SlackNotifier {
    type Payload = SlackMessage;
    type Destination = SlackDestination;

    fn render(
        &self,
        digest: &Digest<impl Borrow<Repository>>,
        date: Date,
    ) -> Result<Option<SlackMessage>, NotifyError> {
        let brief = Brief::from_digest(digest, date)?;
        if brief.scopes.is_empty() {
            return Ok(None);
        }
        let mut message = SlackMessage {
            text: "GitHub Trending".into(),
            mrkdwn: false,
            unfurl_links: false,
            unfurl_media: false,
            blocks: vec![
                json!({"type":"header","text":{"type":"plain_text","text":"GitHub Trending"}}),
            ],
        };
        for scope in brief.scopes {
            message.add_scope(scope)?;
        }
        Ok(Some(message))
    }

    async fn send(
        &self,
        destination: &SlackDestination,
        message: &SlackMessage,
    ) -> Result<(), NotifyError> {
        send_to(POST_MESSAGE, destination, message).await
    }
}

impl SlackMessage {
    fn line(&mut self, text: &str) {
        self.text.push('\n');
        self.text.push_str(text);
    }

    fn add_scope(&mut self, scope: ScopeBrief<'_>) -> Result<(), NotifyError> {
        self.line(&scope.context);
        self.blocks.push(
            json!({"type":"context","elements":[{"type":"plain_text","text":scope.context}]}),
        );
        for list in scope.rankings {
            self.add_ranking(list);
        }
        let label = if scope.source_label.contains('|') {
            "View on GitHub Trending"
        } else {
            &scope.source_label
        };
        let link = format!(
            "<{}|{}>",
            slack_escape(&scope.source_url),
            slack_escape(label)
        );
        self.blocks.push(
            json!({"type":"context","elements":[{"type":"mrkdwn","text":link,"verbatim":true}]}),
        );
        self.line(&format!("{}: {}", scope.source_label, scope.source_url));
        if self.blocks.len() > MAX_BLOCKS || self.text.chars().count() > MAX_FALLBACK_CHARS {
            return Err(NotifyError::TooLarge("Slack"));
        }
        Ok(())
    }

    fn add_ranking(&mut self, list: RankedList<'_>) {
        self.line(list.heading);
        self.blocks.push(json!({"type":"divider"}));
        let mut rows = Vec::with_capacity(list.entries.len());
        for (index, item) in list.entries.into_iter().enumerate() {
            self.line(&format!("{}. {}  ·  {}", index + 1, item.name, item.gain));
            let mut elements = vec![
                json!({"type":"link","url":item.url,"text":item.name}),
                json!({"type":"text","text":format!("  ·  {}",item.gain)}),
            ];
            if let Some(excerpt) = item.excerpt {
                elements.push(json!({"type":"text","text":format!("\n{excerpt}")}));
                self.line(&excerpt);
            }
            rows.push(json!({"type":"rich_text_section","elements":elements}));
        }
        self.blocks.push(json!({"type":"rich_text","elements":[
            {"type":"rich_text_section","elements":[{"type":"text","text":list.heading,"style":{"bold":true}}]},
            {"type":"rich_text_list","style":"ordered","elements":rows}
        ]}));
    }
}

fn slack_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) async fn send_to(
    endpoint: &str,
    destination: &SlackDestination,
    message: &SlackMessage,
) -> Result<(), NotifyError> {
    #[derive(Serialize)]
    struct Post<'a> {
        channel: &'a str,
        #[serde(flatten)]
        message: &'a SlackMessage,
    }
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
        error: Option<String>,
    }

    let request = delivery::client()?
        .post(endpoint)
        .header(AUTHORIZATION, destination.authorization.clone());
    let response = delivery::post(
        request,
        &Post {
            channel: &destination.channel,
            message,
        },
    )
    .await?;
    let reply: Reply =
        serde_json::from_slice(&delivery::reply_bytes(response).await?).map_err(|_| {
            NotifyError::Invalid("invalid Slack response; delivery could not be confirmed")
        })?;
    if reply.ok {
        return Ok(());
    }
    let code = reply.error.filter(|s| {
        !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    });
    Err(NotifyError::SlackRejected(
        code.unwrap_or_else(|| "unknown_error".into()),
    ))
}
