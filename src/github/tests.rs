use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    num::NonZeroUsize,
    thread,
    time::{Duration, Instant},
};

use super::{page::TrendingPage, scan_from};
use crate::{
    digest::{Ranking, Scope},
    output::{Format, write_digest},
};

const EMPTY: &str = "<h2 class='blankslate-heading'>It looks like we don’t have any trending repositories for your choices.</h2>";

fn row(name: &str, gain: &str) -> String {
    format!(
        "<article class='Box-row'><h2><a href='/org/{name}'>org / {name}</a></h2>
      <p>Fast &amp; <em>small</em>.</p><span itemprop='programmingLanguage'>Rust</span>
      <a href='/org/{name}/stargazers'><svg></svg>1,234</a>
      <span><svg class='octicon-star'></svg>{gain}</span></article>"
    )
}

#[test]
fn parses_entities_optional_metadata_and_exact_counts() {
    let html =
        row("tool", "1 star today").replace("<span itemprop='programmingLanguage'>Rust</span>", "");
    let repos = TrendingPage::new().unwrap().parse(&html).unwrap();
    let repo = &repos[0];
    assert_eq!(repo.full_name, "org/tool");
    assert_eq!(repo.url, "https://github.com/org/tool");
    assert_eq!(repo.description.as_deref(), Some("Fast & small."));
    assert_eq!(repo.language, None);
    assert_eq!((repo.stars_today, repo.total_stars), (1, 1234));
}

#[test]
fn recognizes_only_an_explicit_empty_state() {
    let parser = TrendingPage::new().unwrap();
    assert!(parser.parse(EMPTY).unwrap().is_empty());
    assert!(parser.parse("<h1>Something went wrong</h1>").is_err());
    for invalid in [
        "NaN stars today",
        "1,23 stars today",
        "2 stars this week",
        "18446744073709551616 stars today",
    ] {
        assert!(
            parser
                .parse(&(row("valid", "0 stars today") + &row("invalid", invalid)))
                .is_err()
        );
    }
    assert!(parser.parse(&row("../tool", "3 stars today")).is_err());
}

#[test]
fn both_rankings_share_the_page_and_break_ties_in_github_order() {
    let html = row("first", "1 star today")
        + &row("second", "9 stars today")
        + &row("third", "9 stars today");
    let scope = Scope::Global;
    let listing = crate::digest::Listing {
        scope: &scope,
        repositories: TrendingPage::new().unwrap().parse(&html).unwrap(),
    };
    let views = [Ranking::Trending, Ranking::StarsToday]
        .map(|rank| listing.rank(rank, NonZeroUsize::new(2).unwrap()));
    let mut json = Vec::new();
    write_digest(
        &mut json,
        &crate::digest::Digest {
            views: views.into(),
        },
        Format::Json,
    )
    .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let views = json["views"].as_array().unwrap();
    assert_eq!(views[0]["language"], serde_json::Value::Null);
    assert_eq!(views[0]["ranking"], "trending");
    assert_eq!(views[0]["repositories"][0]["full_name"], "org/first");
    assert_eq!(views[1]["ranking"], "stars-today");
    assert_eq!(views[1]["repositories"][0]["full_name"], "org/second");
    assert_eq!(views[1]["repositories"][1]["full_name"], "org/third");
    assert_eq!(views[1]["repositories"].as_array().unwrap().len(), 2);
}

fn serve<T>(server: impl FnOnce(TcpListener) + Send, client: impl FnOnce(&str) -> T) -> T {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/trending", listener.local_addr().unwrap());
    thread::scope(|scope| {
        scope.spawn(|| server(listener));
        client(&url)
    })
}

fn request(listener: &TcpListener) -> (TcpStream, String) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5))
            }
            Err(e) => panic!("expected request: {e}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let path = line.split_whitespace().nth(1).unwrap().to_owned();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
            break;
        }
    }
    (stream, path)
}

fn respond(mut stream: TcpStream, status: u16, body: &[u8]) {
    write!(
        stream,
        "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    stream.write_all(body).unwrap();
}

#[test]
fn overlaps_transfers_and_retries_only_the_failed_language() {
    let scopes = [Scope::Global, Scope::Language("C++".into())];
    let listings = serve(
        |listener| {
            let first = request(&listener);
            let second = request(&listener);
            for (stream, target) in [second, first] {
                match target.as_str() {
                    "/trending?since=daily" => respond(stream, 200, EMPTY.as_bytes()),
                    "/trending?since=daily&l=C%2B%2B" => respond(stream, 502, b""),
                    other => panic!("unexpected target {other}"),
                }
            }
            let (stream, target) = request(&listener);
            assert!(target.ends_with("l=C%2B%2B"));
            respond(stream, 200, row("cpp", "4 stars today").as_bytes());
        },
        |url| scan_from(url, &scopes),
    )
    .unwrap();
    assert!(listings[0].repositories.is_empty());
    assert_eq!(listings[1].repositories[0].full_name, "org/cpp");
}

#[test]
fn reports_rate_limits_and_invalid_encoding() {
    for (status, body, expected) in [(429, &b""[..], "HTTP 429"), (200, &b"\xff"[..], "UTF-8")] {
        let error = serve(
            |listener| respond(request(&listener).0, status, body),
            |url| scan_from(url, &[Scope::Global]).err().unwrap(),
        );
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn truncated_transfers_fail_after_one_retry() {
    let error = serve(
        |listener| {
            for _ in 0..2 {
                let (mut stream, _) = request(&listener);
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10000\r\nConnection: close\r\n\r\npartial").unwrap();
            }
        },
        |url| scan_from(url, &[Scope::Global]).err().unwrap(),
    );
    assert!(error.to_string().contains("request failed"), "{error}");
}

#[test]
fn failed_scan_closes_the_other_in_flight_connection() {
    use std::io::{ErrorKind, Read};
    let scopes = [Scope::Global, Scope::Language("Slow".into())];
    let error = serve(
        |listener| {
            let first = request(&listener);
            let second = request(&listener);
            let (global, mut slow) = if first.1.contains("&l=") {
                (second.0, first.0)
            } else {
                (first.0, second.0)
            };
            respond(global, 429, b"");
            let closed = match slow.read(&mut [0]) {
                Ok(n) => n == 0,
                Err(e) => matches!(
                    e.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ),
            };
            assert!(closed, "pending request should close");
        },
        |url| scan_from(url, &scopes).err().unwrap(),
    );
    assert!(error.to_string().contains("HTTP 429"));
}
