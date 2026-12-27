//! The command line: arguments and dispatch.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::bundle::{self, Mode};
use crate::docs;
use crate::optimize::WasmOpt;
use crate::project::Project;
use crate::size;
use crate::static_site;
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
    Build(BuildCommand),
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
struct BuildCommand {
    #[command(flatten)]
    app: BuildArgs,
    /// Whether a release build makes the WebAssembly file smaller with `wasm-opt`.
    #[arg(long, value_enum, default_value_t)]
    wasm_opt: WasmOpt,
    /// Also write the pages as files, for a static host.
    #[arg(long = "static")]
    static_site: bool,
    /// The folder of the static site. It is replaced as a whole. The default
    /// is `<target-dir>/weave/<app>/site`.
    #[arg(long, value_name = "DIR", requires = "static_site")]
    out: Option<PathBuf>,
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
    bundle::build(project, Mode::Dev)?;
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
        Commands::Build(BuildCommand {
            app,
            wasm_opt,
            static_site: export,
            out,
        }) => {
            if wasm_opt == WasmOpt::Require && !app.release {
                bail!("`--wasm-opt require` needs `--release`: a debug build is not optimized");
            }
            let project = Project::load(&app)?;
            // Before the build, which takes a long time.
            let out = export
                .then(|| static_site::output(&project, out.as_deref()))
                .transpose()?;
            let wasm = bundle::build(&project, Mode::Release(wasm_opt))?;
            if let Some(out) = out {
                static_site::export(&project, &out)?;
                println!("static site: {}", out.display());
                if let Some(wasm) = &wasm {
                    size::report(wasm);
                }
                return Ok(());
            }
            println!("browser package: {}", project.package_dir().display());
            if let Some(wasm) = &wasm {
                size::report(wasm);
            }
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

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use clap::Parser as _;

    use super::{Cli, Commands, run_once};
    use crate::project::Project;

    #[test]
    fn parses_build_dev_and_llm_subcommands() {
        let parsed = Cli::try_parse_from([
            "weave",
            "build",
            "--release",
            "--locked",
            "--manifest-path",
            "a/Cargo.toml",
        ])
        .unwrap();
        let Commands::Build(build) = parsed.command else {
            panic!("expected build")
        };
        assert!(build.app.release);
        assert!(build.app.locked);
        assert_eq!(
            build.app.manifest_path,
            std::path::Path::new("a/Cargo.toml")
        );
        assert_eq!(build.wasm_opt, crate::optimize::WasmOpt::Auto);

        let parsed = Cli::try_parse_from(["weave", "dev", "--no-watch"]).unwrap();
        let Commands::Dev(once) = parsed.command else {
            panic!("expected dev")
        };
        assert!(once.no_watch);
        assert!(once.watch.is_empty());
        assert!(!once.build.release);
        assert!(!once.build.locked);
        assert_eq!(once.build.manifest_path, std::path::Path::new("Cargo.toml"));
        assert!(Cli::try_parse_from(["weave", "dev", "--no-watch", "--watch", "extra"]).is_err());

        let parsed =
            Cli::try_parse_from(["weave", "dev", "--watch", "extra", "--watch", "other"]).unwrap();
        let Commands::Dev(watched) = parsed.command else {
            panic!("expected dev")
        };
        assert!(!watched.no_watch);
        assert_eq!(
            watched.watch,
            ["extra", "other"].map(std::path::PathBuf::from)
        );

        let parsed =
            Cli::try_parse_from(["weave", "llm", "--topic", "outline", "--format", "json"])
                .unwrap();
        let Commands::Llm { topic, format } = parsed.command else {
            panic!("expected llm")
        };
        assert_eq!(topic, "outline");
        assert_eq!(format, "json");
    }

    #[test]
    fn run_once_errors_when_build_or_binary_fails() {
        let base = std::env::temp_dir().join(format!("weave-cli-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let bin_dir = base.join("target/debug");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let bin = bin_dir.join("demo");
        std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let project = Project {
            manifest_path: base.join("Cargo.toml"),
            name: "demo".into(),
            library: None,
            binary: None,
            workspace_root: base.clone(),
            target_dir: base.join("target"),
            release: false,
            locked: false,
        };
        // Manifest does not exist, so `bundle::build` fails cleanly before spawning.
        assert!(run_once(&project).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
