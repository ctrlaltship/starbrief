use std::{borrow::Borrow, collections::HashSet};

use reqwest::Url;
use time::Date;

use super::NotifyError;
use crate::digest::{Digest, Ranking, Repository, View, valid_repository_name};

const EXCERPT_CHARS: usize = 135;

pub(super) struct Brief<'a> {
    pub scopes: Vec<ScopeBrief<'a>>,
}

pub(super) struct ScopeBrief<'a> {
    pub context: String,
    pub source_label: String,
    pub source_url: String,
    pub rankings: Vec<RankedList<'a>>,
}

pub(super) struct RankedList<'a> {
    pub heading: &'static str,
    pub entries: Vec<Entry<'a>>,
}

pub(super) struct Entry<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub gain: String,
    pub excerpt: Option<String>,
}

impl<'a> Brief<'a> {
    pub fn from_digest(
        digest: &'a Digest<impl Borrow<Repository>>,
        date: Date,
    ) -> Result<Self, NotifyError> {
        let mut scopes = Vec::new();
        let mut described = HashSet::new();
        for group in digest.views.chunk_by(|a, b| a.language == b.language) {
            let rankings = group
                .iter()
                .filter(|v| !v.repositories.is_empty())
                .map(|view| ranked_list(view, &mut described))
                .collect::<Result<Vec<_>, _>>()?;
            let Some(first) = rankings.first() else {
                continue;
            };
            let language = group.first().and_then(|view| view.language.as_deref());
            let label = language.unwrap_or("All languages");
            if label.is_empty() || label.chars().any(char::is_control) || label.len() > 200 {
                return Err(NotifyError::Invalid("invalid digest language"));
            }
            let count = first.entries.len();
            let size = if rankings.len() == 1 {
                format!("Top {count}")
            } else if rankings.iter().all(|list| list.entries.len() == count) {
                format!("Top {count} per ranking")
            } else {
                format!("{} rankings", rankings.len())
            };
            let context = format!(
                "{label}  ·  {:.3} {}, {}  ·  {size}",
                date.month().to_string(),
                date.day(),
                date.year()
            );
            scopes.push(ScopeBrief {
                context,
                source_label: language.map_or_else(
                    || "View GitHub Trending".to_owned(),
                    |lang| format!("View {lang} on GitHub Trending"),
                ),
                source_url: trending_url(language)?,
                rankings,
            });
        }
        Ok(Self { scopes })
    }
}

fn ranked_list<'a>(
    view: &'a View<impl Borrow<Repository>>,
    described: &mut HashSet<&'a str>,
) -> Result<RankedList<'a>, NotifyError> {
    let heading = match view.ranking {
        Ranking::Trending => "GitHub’s ranking",
        Ranking::StarsToday => "Most stars gained today",
    };
    let entries = view
        .repositories
        .iter()
        .map(|repo| entry(repo.borrow(), described))
        .collect::<Result<_, _>>()?;
    Ok(RankedList { heading, entries })
}

fn entry<'a>(
    repo: &'a Repository,
    described: &mut HashSet<&'a str>,
) -> Result<Entry<'a>, NotifyError> {
    if !valid_repository_name(&repo.full_name)
        || repo.url.strip_prefix("https://github.com/") != Some(repo.full_name.as_str())
    {
        return Err(NotifyError::Invalid(
            "digest contains an invalid GitHub repository link",
        ));
    }
    let excerpt = repo
        .description
        .as_deref()
        .filter(|_| !described.contains(repo.full_name.as_str()))
        .and_then(description_excerpt);
    if excerpt.is_some() {
        described.insert(&repo.full_name);
    }
    let number = repo.stars_today.to_string();
    let mut gain = String::from("+");
    for (index, digit) in number.char_indices() {
        if index != 0 && (number.len() - index).is_multiple_of(3) {
            gain.push(',');
        }
        gain.push(digit);
    }
    gain.push_str(if repo.stars_today == 1 {
        " star today"
    } else {
        " stars today"
    });
    Ok(Entry {
        name: &repo.full_name,
        url: &repo.url,
        gain,
        excerpt,
    })
}

fn description_excerpt(text: &str) -> Option<String> {
    let mut result = String::new();
    for word in text.split_whitespace() {
        let word: String = word
            .chars()
            .filter(|ch| !ch.is_control())
            .take(EXCERPT_CHARS + 1)
            .collect();
        if word.is_empty() {
            continue;
        }
        let space = usize::from(!result.is_empty());
        if result.chars().count() + space + word.chars().count() > EXCERPT_CHARS {
            if result.is_empty() {
                result.extend(word.chars().take(EXCERPT_CHARS - 1));
            }
            if result.chars().count() == EXCERPT_CHARS {
                result.pop();
            }
            result.push('…');
            break;
        }
        if space > 0 {
            result.push(' ');
        }
        result.push_str(&word);
        if word.ends_with(['.', '!', '?']) {
            break;
        }
    }
    (!result.is_empty()).then_some(result)
}

fn trending_url(language: Option<&str>) -> Result<String, NotifyError> {
    let mut url = Url::parse("https://github.com/trending")
        .map_err(|_| NotifyError::Invalid("invalid Trending URL"))?;
    url.query_pairs_mut().append_pair("since", "daily");
    if let Some(name) = language {
        if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            url.set_path(&format!("/trending/{}", name.to_ascii_lowercase()));
        } else {
            url.query_pairs_mut().append_pair("l", name);
        }
    }
    Ok(url.into())
}
