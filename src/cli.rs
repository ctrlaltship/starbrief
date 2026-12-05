use std::num::NonZeroUsize;

use lexopt::{Parser, prelude::*};

use crate::{
    digest::{Ranking, Scope},
    output::Format,
};

pub const HELP: &str = "\
Daily GitHub Trending digests

Usage: starbrief [digest] [OPTIONS]
       starbrief notify <slack|teams> [OPTIONS]
       starbrief notify --help

  --language NAME   GitHub language, or 'all' for the global page. Repeatable.
  --rank ORDER      trending (default), stars-today, or both
  --limit N         Maximum repositories per view (default 5)
  --format FORMAT   text (default) or json
  -h, --help        Show help
  -V, --version     Show version";

pub enum Command {
    Digest(Options),
    Notify(crate::notify_command::Options),
    NotifyHelp,
    Help,
    Version,
}

pub struct Options {
    pub scopes: Vec<Scope>,
    pub rankings: &'static [Ranking],
    pub limit: NonZeroUsize,
    pub format: Format,
}

const DEFAULT_LIMIT: NonZeroUsize = NonZeroUsize::new(5).unwrap();

pub fn parse(mut parser: Parser) -> Result<Command, lexopt::Error> {
    let mut options = Options {
        scopes: Vec::new(),
        rankings: &[Ranking::Trending],
        limit: DEFAULT_LIMIT,
        format: Format::Text,
    };
    let mut next = parser.next()?;
    if matches!(&next, Some(Value(value)) if value == "notify") {
        return crate::notify_command::parse(parser);
    }
    if matches!(&next, Some(Value(value)) if value == "digest") {
        next = parser.next()?;
    }
    while let Some(arg) = next {
        match arg {
            Long("language") => add_scope(&mut options.scopes, parser.value()?.string()?)?,
            Long("rank") => {
                options.rankings = match parser.value()?.string()?.as_str() {
                    "trending" => &[Ranking::Trending],
                    "stars-today" => &[Ranking::StarsToday],
                    "both" => &[Ranking::Trending, Ranking::StarsToday],
                    _ => return Err("--rank expects trending, stars-today, or both".into()),
                }
            }
            Long("limit") => {
                options.limit = parser
                    .value()?
                    .parse()
                    .map_err(|_| "--limit expects a positive integer")?
            }
            Long("format") => {
                options.format = match parser.value()?.string()?.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    _ => return Err("--format expects text or json".into()),
                }
            }
            Short('h') | Long("help") => return Ok(Command::Help),
            Short('V') | Long("version") => return Ok(Command::Version),
            _ => return Err(arg.unexpected()),
        }
        next = parser.next()?;
    }
    if options.scopes.is_empty() {
        options.scopes.push(Scope::Global);
    }
    Ok(Command::Digest(options))
}

fn add_scope(scopes: &mut Vec<Scope>, value: String) -> Result<(), lexopt::Error> {
    let name = value.trim();
    if name.is_empty() || value.chars().any(char::is_control) || name.starts_with('-') {
        return Err("--language expects a language name or all".into());
    }
    let scope = if name.eq_ignore_ascii_case("all") {
        Scope::Global
    } else {
        Scope::Language(name.to_owned())
    };
    if !scopes.iter().any(|existing| match (existing, &scope) {
        (Scope::Global, Scope::Global) => true,
        (Scope::Language(a), Scope::Language(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }) {
        scopes.push(scope);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_first_occurrence_of_each_language_and_global_scope() {
        let parser = Parser::from_args([
            "--language",
            "Rust",
            "--language",
            "all",
            "--language",
            "rust",
            "--language",
            "ALL",
        ]);
        let Command::Digest(options) = parse(parser).unwrap() else {
            panic!("expected digest")
        };
        assert_eq!(
            options.scopes,
            [Scope::Language("Rust".into()), Scope::Global]
        );
    }
}
