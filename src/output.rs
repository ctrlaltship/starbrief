use std::io::{self, Write};

use crate::digest::{Digest, Repository, View};

pub enum Format {
    Text,
    Json,
}

pub fn write_digest(
    out: &mut impl Write,
    digest: &Digest<&Repository>,
    format: Format,
) -> io::Result<()> {
    match format {
        Format::Json => {
            serde_json::to_writer(&mut *out, digest)?;
            writeln!(out)
        }
        Format::Text => {
            for (index, view) in digest.views.iter().enumerate() {
                if index > 0 {
                    writeln!(out)?;
                }
                write_view(out, view)?;
            }
            Ok(())
        }
    }
}

fn write_view(out: &mut impl Write, view: &View<&Repository>) -> io::Result<()> {
    writeln!(
        out,
        "{} · {}",
        view.ranking.label(),
        view.language.as_deref().unwrap_or("All languages")
    )?;
    if view.repositories.is_empty() {
        return writeln!(out, "No trending repositories.");
    }
    for (index, repo) in view.repositories.iter().enumerate() {
        write!(
            out,
            "{}. {}  +{} today",
            index + 1,
            repo.full_name,
            repo.stars_today
        )?;
        if let Some(language) = &repo.language {
            write!(out, "  {language}")?;
        }
        writeln!(out, "\n   {}", repo.url)?;
        if let Some(description) = &repo.description {
            writeln!(out, "   {description}")?;
        }
    }
    Ok(())
}
