use std::{
    env,
    error::Error,
    fs::File,
    io::{self, IsTerminal, Read, Write},
    path::PathBuf,
};

use lexopt::{Parser, prelude::*};
use starbrief::{
    digest::Digest,
    notify::{Notifier, SlackDestination, SlackNotifier, TeamsDestination, TeamsNotifier},
};
use time::{Date, OffsetDateTime, macros::format_description};

use crate::cli::Command;

pub const HELP: &str = "\
Usage: starbrief notify <slack|teams> [OPTIONS]

  --input FILE    Digest JSON, or - for stdin (default)
  --render-only   Print provider JSON without credentials; prints null for an empty digest
  --channel ID    Destination channel for Slack delivery
  --date DATE     Reporting date as YYYY-MM-DD (default today in UTC)
  -h, --help      Show help

Slack uses SLACK_TOKEN. Teams uses TEAMS_WEBHOOK_URL and optional TEAMS_BEARER_TOKEN.";

const MAX_DIGEST_BYTES: usize = 2 * 1024 * 1024;

pub struct Options {
    input: Option<PathBuf>,
    date: Option<Date>,
    target: Target,
}

enum Operation<D> {
    Render,
    Send(D),
}
enum Target {
    Slack(Operation<String>),
    Teams(Operation<()>),
}

pub fn parse(mut parser: Parser) -> Result<Command, lexopt::Error> {
    let provider = match parser.next()? {
        Some(Short('h') | Long("help")) => return Ok(Command::NotifyHelp),
        Some(Value(name)) => name.string()?,
        _ => return Err("notify expects slack or teams".into()),
    };
    if !matches!(provider.as_str(), "slack" | "teams") {
        return Err("notify expects slack or teams".into());
    }
    let mut input = None;
    let mut date = None;
    let mut channel = None;
    let mut render_only = false;
    while let Some(arg) = parser.next()? {
        match arg {
            Long("input") => input = Some(PathBuf::from(parser.value()?)),
            Long("date") => {
                let value = parser.value()?.string()?;
                date = Some(
                    Date::parse(&value, format_description!("[year]-[month]-[day]"))
                        .map_err(|_| "--date expects YYYY-MM-DD")?,
                );
            }
            Long("channel") => channel = Some(parser.value()?.string()?),
            Long("render-only") => render_only = true,
            Long("help") | Short('h') => return Ok(Command::NotifyHelp),
            _ => return Err(arg.unexpected()),
        }
    }
    let target = match (provider.as_str(), render_only, channel) {
        ("slack", false, Some(id)) => Target::Slack(Operation::Send(id)),
        ("slack", false, None) => return Err("Slack delivery requires --channel ID".into()),
        (_, _, Some(_)) => return Err("--channel is only used for direct Slack delivery".into()),
        ("slack", true, None) => Target::Slack(Operation::Render),
        (_, true, None) => Target::Teams(Operation::Render),
        (_, false, None) => Target::Teams(Operation::Send(())),
    };
    Ok(Command::Notify(Options {
        input,
        date,
        target,
    }))
}

pub fn run(options: Options, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let digest = match options.input {
        Some(path) if path.as_os_str() != "-" => read_digest(File::open(&path).map_err(|e| {
            io::Error::new(e.kind(), format!("could not open {}: {e}", path.display()))
        })?)?,
        _ if io::stdin().is_terminal() => {
            return Err("use --input FILE or pipe digest JSON to stdin".into());
        }
        _ => read_digest(io::stdin().lock())?,
    };
    let date = options
        .date
        .unwrap_or_else(|| OffsetDateTime::now_utc().date());
    match options.target {
        Target::Slack(op) => execute(
            SlackNotifier,
            &digest,
            date,
            op,
            |id| Ok(SlackDestination::new(&id, &required_env("SLACK_TOKEN")?)?),
            out,
        ),
        Target::Teams(op) => execute(
            TeamsNotifier,
            &digest,
            date,
            op,
            |()| {
                let url = required_env("TEAMS_WEBHOOK_URL")?;
                let token = match env::var("TEAMS_BEARER_TOKEN") {
                    Ok(value) => Some(value),
                    Err(env::VarError::NotPresent) => None,
                    Err(_) => return Err("invalid TEAMS_BEARER_TOKEN".into()),
                };
                Ok(TeamsDestination::new(&url, token.as_deref())?)
            },
            out,
        ),
    }
}

fn read_digest(reader: impl Read) -> Result<Digest, Box<dyn Error>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_DIGEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_DIGEST_BYTES {
        return Err("digest exceeds the 2 MiB input limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| {
        format!(
            "invalid digest JSON at line {}, column {}",
            e.line(),
            e.column()
        )
        .into()
    })
}

fn required_env(key: &str) -> Result<String, Box<dyn Error>> {
    env::var(key).map_err(|_| format!("set {key} for direct delivery").into())
}

fn execute<N: Notifier, D>(
    provider: N,
    digest: &Digest,
    date: Date,
    operation: Operation<D>,
    destination: impl FnOnce(D) -> Result<N::Destination, Box<dyn Error>>,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let message = provider.render(digest, date)?;
    match operation {
        Operation::Render => {
            serde_json::to_writer(&mut *out, &message).map_err(io::Error::from)?;
            writeln!(out)?;
        }
        Operation::Send(config) => {
            let Some(message) = message else {
                return Ok(());
            };
            let destination = destination(config)?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(provider.send(&destination, &message))?;
        }
    }
    Ok(())
}
