use scraper::{ElementRef, Html, Selector};

use crate::digest::Repository;

pub struct TrendingPage {
    rows: Selector,
    heading: Selector,
    description: Selector,
    language: Selector,
    stargazers: Selector,
    daily_star_icon: Selector,
    empty_heading: Selector,
}

impl TrendingPage {
    pub fn new() -> Result<Self, String> {
        fn selector(css: &str) -> Result<Selector, String> {
            Selector::parse(css)
                .map_err(|error| format!("invalid built-in selector {css}: {error:?}"))
        }
        Ok(Self {
            rows: selector("article.Box-row")?,
            heading: selector("h2 a[href]")?,
            description: selector("p")?,
            language: selector("[itemprop=programmingLanguage]")?,
            stargazers: selector("a[href$='/stargazers']")?,
            daily_star_icon: selector("span > svg.octicon-star")?,
            empty_heading: selector(".blankslate-heading")?,
        })
    }

    pub fn parse(&self, html: &str) -> Result<Vec<Repository>, String> {
        let document = Html::parse_document(html);
        let repositories = document
            .select(&self.rows)
            .enumerate()
            .map(|(index, row)| {
                self.repository(row)
                    .map_err(|error| format!("repository {}: {error}", index + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if repositories.is_empty()
            && !document
                .select(&self.empty_heading)
                .any(|heading| text(heading).contains("any trending repositories for your choices"))
        {
            return Err("unrecognized GitHub Trending page".into());
        }
        Ok(repositories)
    }

    fn repository(&self, row: ElementRef<'_>) -> Result<Repository, &'static str> {
        let full_name = row
            .select(&self.heading)
            .next()
            .and_then(|heading| heading.attr("href"))
            .and_then(repository_name)
            .ok_or("missing or invalid repository link")?;
        let total_stars = row
            .select(&self.stargazers)
            .next()
            .and_then(|link| count(&text(link)))
            .ok_or("missing or invalid total star count")?;
        let stars_today = row
            .select(&self.daily_star_icon)
            .filter_map(|icon| icon.parent().and_then(ElementRef::wrap))
            .find_map(|span| daily_count(&text(span)))
            .ok_or("missing or invalid daily star count")?;
        Ok(Repository {
            full_name: full_name.to_owned(),
            url: format!("https://github.com/{full_name}"),
            description: row
                .select(&self.description)
                .next()
                .map(text)
                .filter(|s| !s.is_empty()),
            language: row
                .select(&self.language)
                .next()
                .map(text)
                .filter(|s| !s.is_empty()),
            stars_today,
            total_stars,
        })
    }
}

fn repository_name(href: &str) -> Option<&str> {
    let path = href.strip_prefix('/')?;
    let (owner, repo) = path.split_once('/')?;
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (valid(owner) && valid(repo)).then_some(path)
}

fn daily_count(label: &str) -> Option<u64> {
    let number = label
        .strip_suffix(" stars today")
        .or_else(|| label.strip_suffix(" star today"))?;
    count(number)
}

fn count(value: &str) -> Option<u64> {
    let mut groups = value.split(',');
    let first = groups.next()?;
    if first.is_empty() || (first.len() > 3 && value.contains(',')) {
        return None;
    }
    if !groups.all(|group| group.len() == 3) {
        return None;
    }
    value
        .bytes()
        .filter(|&b| b != b',')
        .try_fold(0u64, |total, byte| {
            if !byte.is_ascii_digit() {
                return None;
            }
            total.checked_mul(10)?.checked_add(u64::from(byte - b'0'))
        })
}

fn text(element: ElementRef<'_>) -> String {
    let mut result = String::new();
    let mut space = false;
    for ch in element.text().flat_map(str::chars) {
        if ch.is_whitespace() {
            space = !result.is_empty();
        } else if !ch.is_control() {
            if space {
                result.push(' ');
            }
            result.push(ch);
            space = false;
        }
    }
    result
}
