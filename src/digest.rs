use std::{cmp::Reverse, num::NonZeroUsize};

use serde::Serialize;

#[derive(Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Language(String),
}

impl Scope {
    pub fn language(&self) -> Option<&str> {
        match self {
            Self::Global => None,
            Self::Language(name) => Some(name),
        }
    }

    pub fn label(&self) -> &str {
        self.language().unwrap_or("All languages")
    }
}

#[derive(Debug, Serialize)]
pub struct Repository {
    pub full_name: String,
    pub url: String,
    pub description: Option<String>,
    pub language: Option<String>,
    pub stars_today: u64,
    pub total_stars: u64,
}

pub struct Listing<'a> {
    pub scope: &'a Scope,
    pub repositories: Vec<Repository>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ranking {
    Trending,
    StarsToday,
}

impl Ranking {
    pub fn label(self) -> &'static str {
        match self {
            Self::Trending => "GitHub Trending",
            Self::StarsToday => "Stars gained today",
        }
    }
}

#[derive(Serialize)]
pub struct View<'a> {
    pub language: Option<&'a str>,
    pub ranking: Ranking,
    pub repositories: Vec<&'a Repository>,
}

impl Listing<'_> {
    pub fn rank(&self, ranking: Ranking, limit: NonZeroUsize) -> View<'_> {
        let repositories = match ranking {
            Ranking::Trending => self.repositories.iter().take(limit.get()).collect(),
            Ranking::StarsToday => {
                let mut ordered: Vec<_> = self.repositories.iter().collect();
                ordered.sort_by_key(|repo| Reverse(repo.stars_today));
                ordered.truncate(limit.get());
                ordered
            }
        };
        View {
            language: self.scope.language(),
            ranking,
            repositories,
        }
    }
}
