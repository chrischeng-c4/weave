//! The `weave` command.

mod bundle;
mod cli;
mod docs;
mod optimize;
mod package;
mod profile;
mod project;
mod size;
mod static_site;
mod watch;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("weave: {error:#}");
            ExitCode::FAILURE
        }
    }
}
