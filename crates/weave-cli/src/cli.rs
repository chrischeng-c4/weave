//! The command line: arguments and dispatch.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::bundle;
use crate::docs;
use crate::project::Project;
use crate::watch;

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
    /// Build the app and run its server. Build again after each change.
    Dev(DevArgs),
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

#[derive(Args)]
struct DevArgs {
    #[command(flatten)]
    build: BuildArgs,
    /// Watch this file or folder too. You can give it more than one time.
    #[arg(long, value_name = "PATH")]
    watch: Vec<PathBuf>,
    /// Build and run one time. Do not watch the files.
    #[arg(long, conflicts_with = "watch")]
    no_watch: bool,
}

/// `weave dev --no-watch`: one build, then the server until it stops.
fn run_once(project: &Project) -> Result<()> {
    bundle::build(project)?;
    let binary = project.server_binary();
    let mut command = Command::new(&binary);
    command.env("WEAVE_PKG_DIR", project.package_dir());
    if std::env::var_os("WEAVE_PUBLIC_DIR").is_none() {
        command.env("WEAVE_PUBLIC_DIR", project.public_dir());
    }
    let status = command
        .status()
        .with_context(|| format!("cannot run {}", binary.display()))?;
    if !status.success() {
        bail!("the server stopped with {status}");
    }
    Ok(())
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
            let project = Project::load(&args.build)?;
            if args.no_watch {
                run_once(&project)
            } else {
                watch::run(&project, &args.watch)
            }
        }
        Commands::Llm { topic, format } => {
            println!("{}", docs::render(&topic, &format)?);
            Ok(())
        }
    }
}
