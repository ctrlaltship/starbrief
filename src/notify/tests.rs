use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use reqwest::Url;
use serde_json::{Value, json};
use time::macros::date;

use super::*;

const DATE: Date = date!(2026 - 12 - 05);

fn sample() -> Digest {
    serde_json::from_str(include_str!("../../tests/fixtures/rust-digest.json")).unwrap()
}

#[test]
fn slack_payload_matches_the_approved_message() {
    let expected: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/slack-message.json")).unwrap();
    let message = SlackNotifier.render(&sample(), DATE).unwrap().unwrap();
    assert_eq!(serde_json::to_value(message).unwrap(), expected);
}

#[test]
fn teams_card_preserves_both_rankings_and_description_text_is_literal() {
    let mut digest = sample();
    digest.views[0].repositories[0].description =
        Some("[open](https://example.com) <@here>.".into());
    let card = serde_json::to_value(TeamsNotifier.render(&digest, DATE).unwrap()).unwrap();
    let attachment = &card["attachments"][0];
    assert_eq!(card["type"], "message");
    assert_eq!(
        attachment["contentType"],
        "application/vnd.microsoft.card.adaptive"
    );
    assert_eq!(attachment["content"]["version"], "1.2");
    let body = attachment["content"]["body"].as_array().unwrap();
    assert_eq!(body[2]["text"], "GitHub’s ranking");
    assert_eq!(
        body[3]["inlines"][1]["selectAction"]["url"],
        digest.views[0].repositories[0].url
    );
    assert_eq!(
        body[4]["inlines"][0],
        json!({"type":"TextRun","text":"[open](https://example.com) <@here>."})
    );
    assert_eq!(body[7]["text"], "Most stars gained today");
    assert_eq!(
        body[8]["inlines"][1]["text"],
        digest.views[1].repositories[0].full_name
    );
    assert_eq!(
        body[9]["inlines"][1]["text"],
        digest.views[1].repositories[1].full_name
    );
    assert_eq!(
        body.last().unwrap()["inlines"][0]["selectAction"]["url"],
        "https://github.com/trending/rust?since=daily"
    );
}

#[test]
fn dates_scopes_and_excerpts_work_for_saved_digests() {
    let mut digest = sample();
    digest.views[0].language = None;
    digest.views[1].language = Some("C++".into());
    digest.views[0].repositories[0].description = Some("🐙".repeat(150));
    digest.views[0].repositories[0].stars_today = 1;
    digest.views[1].repositories[1].stars_today = 1_234_567;
    let message = SlackNotifier
        .render(&digest, date!(2024 - 02 - 29))
        .unwrap()
        .unwrap();
    let payload = serde_json::to_value(message).unwrap();
    let text = payload["text"].as_str().unwrap();
    for phrase in [
        "All languages  ·  Feb 29, 2024  ·  Top 2",
        "C++  ·  Feb 29, 2024",
        "+1 star today",
        "+1,234,567 stars today",
        "https://github.com/trending?since=daily&l=C%2B%2B",
    ] {
        assert!(text.contains(phrase), "{text}");
    }
    let excerpt = text.lines().find(|line| line.starts_with('🐙')).unwrap();
    assert_eq!(excerpt.chars().count(), 135);
    assert!(excerpt.ends_with('…'));
}

#[test]
fn rejects_unsafe_links_and_excessive_messages_before_delivery() {
    let mut digest = sample();
    digest.views[0].repositories[0].url = "https://example.com/redirect".into();
    assert!(matches!(
        SlackNotifier.render(&digest, DATE),
        Err(NotifyError::Invalid(_))
    ));
    assert!(matches!(
        TeamsNotifier.render(&digest, DATE),
        Err(NotifyError::Invalid(_))
    ));

    let mut digest = sample();
    for index in 0..60 {
        let mut view = sample().views.remove(0);
        view.language = Some(format!("lang-{index}"));
        digest.views.push(view);
    }
    assert!(matches!(
        SlackNotifier.render(&digest, DATE),
        Err(NotifyError::TooLarge("Slack"))
    ));
    assert!(matches!(
        TeamsNotifier.render(&digest, DATE),
        Err(NotifyError::TooLarge("Teams"))
    ));
}

#[test]
fn invalid_destinations_and_tokens_are_rejected_without_disclosure() {
    for url in [
        "not-a-url",
        "http://example.com/secret",
        "https://user:secret@example.com/",
        "https://example.com/#secret",
    ] {
        let error = TeamsDestination::new(url, None).err().unwrap();
        assert!(!error.to_string().contains("secret"));
    }
    for token in ["", "secret\r\nX-Header: value"] {
        assert!(SlackDestination::new("C123", token).is_err());
        assert!(TeamsDestination::new("https://example.com/", Some(token)).is_err());
    }
    assert!(SlackDestination::new("#channel", "example").is_err());
}

struct Received {
    headers: String,
    body: Value,
}

fn exchange(
    response: &str,
    send: impl FnOnce(Url) -> Result<(), NotifyError>,
) -> (Received, Result<(), NotifyError>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = Url::parse(&format!(
        "http://{}/?sig=private-test-value",
        listener.local_addr().unwrap()
    ))
    .unwrap();
    thread::scope(|scope| {
        let server = scope.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("missing local POST: {e}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut headers).unwrap() > 0);
            }
            let headers = headers.to_ascii_lowercase();
            assert!(headers.starts_with("post "));
            let length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse::<usize>()
                .unwrap();
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            socket.write_all(response.as_bytes()).unwrap();
            Received {
                headers,
                body: serde_json::from_slice(&bytes).unwrap(),
            }
        });
        let result = send(endpoint);
        (server.join().unwrap(), result)
    })
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn slack_exchange(response: &str) -> (Received, Result<(), NotifyError>) {
    let destination = SlackDestination::new("C1234", "test-bot").unwrap();
    let message = SlackNotifier.render(&sample(), DATE).unwrap().unwrap();
    exchange(response, |url| {
        runtime().block_on(slack::send_to(url.as_str(), &destination, &message))
    })
}

#[test]
fn slack_delivery_requires_confirmed_success_and_posts_to_the_trusted_channel() {
    let (request, result) =
        slack_exchange("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\":true}");
    result.unwrap();
    assert!(
        request
            .headers
            .contains("authorization: bearer test-bot\r\n")
    );
    assert_eq!(request.body["channel"], "C1234");
    assert!(request.body["blocks"].is_array());

    let (_, rejected) = slack_exchange(
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\":false,\"error\":\"not_in_channel\"}",
    );
    assert!(matches!(rejected, Err(NotifyError::SlackRejected(code)) if code == "not_in_channel"));
    let (_, truncated) = slack_exchange("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{");
    assert!(matches!(truncated, Err(NotifyError::Transport)));
}

#[test]
fn delivery_preserves_rate_limits_and_stops_at_redirects() {
    let (_, limited) =
        slack_exchange("HTTP/1.1 429 Rate Limited\r\nRetry-After: 30\r\nContent-Length: 0\r\n\r\n");
    assert!(matches!(limited, Err(NotifyError::RetryAfter(30))));
    let (_, redirect) = slack_exchange(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: /private\r\nContent-Length: 0\r\n\r\n",
    );
    assert!(matches!(redirect, Err(NotifyError::Status(307))));
}

#[test]
fn teams_workflow_accepts_both_trigger_auth_modes() {
    let message = TeamsNotifier.render(&sample(), DATE).unwrap().unwrap();
    for token in [None, Some("test-identity")] {
        let auth = token.map(delivery::bearer).transpose().unwrap();
        let (request, result) = exchange(
            "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n",
            |url| runtime().block_on(teams::send_to(&url, auth.as_ref(), &message)),
        );
        result.unwrap();
        assert_eq!(
            request
                .headers
                .contains("authorization: bearer test-identity"),
            token.is_some()
        );
        assert_eq!(
            request.body["attachments"][0]["content"]["type"],
            "AdaptiveCard"
        );
    }
}

#[test]
fn ranked_listings_render_without_serializing_or_copying_repositories() {
    use crate::digest::{Listing, Ranking, Scope};
    use std::num::NonZeroUsize;
    let listing = Listing {
        scope: &Scope::Global,
        repositories: sample().views.remove(0).repositories,
    };
    let digest = Digest {
        views: vec![listing.rank(Ranking::Trending, NonZeroUsize::MIN)],
    };
    let message = SlackNotifier.render(&digest, DATE).unwrap().unwrap();
    let payload = serde_json::to_value(message).unwrap();
    assert!(
        payload["text"]
            .as_str()
            .unwrap()
            .contains(&listing.repositories[0].full_name)
    );
}

#[test]
fn unconfirmed_or_oversized_slack_replies_fail_without_echoing_content() {
    for reply in [
        "{\"error\":\"private-test-value\"}".to_string(),
        "x".repeat(256 * 1024 + 1),
    ] {
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        );
        let (_, result) = slack_exchange(&response);
        let error = result.unwrap_err();
        assert!(matches!(error, NotifyError::Invalid(_)));
        assert!(!error.to_string().contains("private-test-value"));
    }
}
