#![forbid(unsafe_code)]

mod cli;
mod github;
mod notify_command;
mod output;

use std::{
    error::Error,
    io::{self, Write},
    process::ExitCode,
};

use cli::Command;
use starbrief::digest::{self, Digest};

fn main() -> ExitCode {
    let command = match cli::parse(lexopt::Parser::from_env()) {
        Ok(command) => command,
        Err(error) => {
            let _ = writeln!(
                io::stderr().lock(),
                "starbrief: {error}\nTry 'starbrief --help'."
            );
            return ExitCode::from(2);
        }
    };
    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "starbrief: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<(), Box<dyn Error>> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    match command {
        Command::Help => writeln!(out, "{}", cli::HELP)?,
        Command::Version => writeln!(out, "starbrief {}", env!("CARGO_PKG_VERSION"))?,
        Command::Notify(options) => notify_command::run(options, &mut out)?,
        Command::NotifyHelp => writeln!(out, "{}", notify_command::HELP)?,
        Command::Digest(options) => {
            let listings = github::scan(&options.scopes)?;
            let views: Vec<_> = listings
                .iter()
                .flat_map(|listing| {
                    options
                        .rankings
                        .iter()
                        .map(|&ranking| listing.rank(ranking, options.limit))
                })
                .collect();
            output::write_digest(&mut out, &Digest { views }, options.format)?;
        }
    }
    Ok(out.flush()?)
}
