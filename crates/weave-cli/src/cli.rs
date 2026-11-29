//! The command line: arguments and dispatch.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::bundle;
use crate::docs;
use crate::project::Project;

#[derive(Parser)]
#[command(name = "weave", version, about = "Builds and runs a weave app.")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Build the browser package and the server of an app.
    Build(BuildArgs),
    /// Build the app, then run its server. It does not watch the files.
    Dev(BuildArgs),
    /// Print the documentation for agents. It works offline.
    Llm {
        /// The topic. `outline` lists the topics.
        #[arg(long, default_value = "outline")]
        topic: String,
        /// `md` or `json`.
        #[arg(long, default_value = "md")]
        format: String,
    },
}

/// The arguments that `build` and `dev` share.
#[derive(Args)]
pub(crate) struct BuildArgs {
    /// The `Cargo.toml` of the app.
    #[arg(long, default_value = "Cargo.toml")]
    pub(crate) manifest_path: PathBuf,
    /// Build with optimizations.
    #[arg(long)]
    pub(crate) release: bool,
    /// Pass `--locked` to Cargo: fail if `Cargo.lock` must change.
    #[arg(long)]
    pub(crate) locked: bool,
}

pub(crate) fn run() -> Result<()> {
    match Cli::parse().command {
        Commands::Build(args) => {
            let project = Project::load(&args)?;
            bundle::build(&project)?;
            println!("browser package: {}", project.package_dir().display());
            println!("server: {}", project.server_binary().display());
            println!(
                "next: WEAVE_PKG_DIR={} {}",
                project.package_dir().display(),
                project.server_binary().display()
            );
            Ok(())
        }
        Commands::Dev(args) => {
            let project = Project::load(&args)?;
            bundle::build(&project)?;
            let binary = project.server_binary();
            let status = Command::new(&binary)
                .env("WEAVE_PKG_DIR", project.package_dir())
                .status()
                .with_context(|| format!("cannot run {}", binary.display()))?;
            if !status.success() {
                bail!("the server stopped with {status}");
            }
            Ok(())
        }
        Commands::Llm { topic, format } => {
            println!("{}", docs::render(&topic, &format)?);
            Ok(())
        }
    }
}
