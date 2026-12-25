//! What the CLI knows about the app: its name and where Cargo puts its output.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::cli::BuildArgs;

pub(crate) struct Project {
    pub(crate) manifest_path: PathBuf,
    /// The package name, as in `Cargo.toml`.
    pub(crate) name: String,
    /// The folder of the `Cargo.toml` of the workspace.
    pub(crate) workspace_root: PathBuf,
    pub(crate) target_dir: PathBuf,
    pub(crate) release: bool,
    pub(crate) locked: bool,
}

/// The Cargo that started this process, or `cargo` from `PATH`.
pub(crate) fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")))
}

impl Project {
    pub(crate) fn load(args: &BuildArgs) -> Result<Self> {
        let manifest_path = args
            .manifest_path
            .canonicalize()
            .with_context(|| format!("cannot find {}", args.manifest_path.display()))?;
        let output = cargo()
            .args(["metadata", "--format-version", "1", "--no-deps"])
            .arg("--manifest-path")
            .arg(&manifest_path)
            .output()
            .context("cannot run `cargo metadata`")?;
        if !output.status.success() {
            bail!(
                "`cargo metadata` failed:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let metadata: Value =
            serde_json::from_slice(&output.stdout).context("cannot read `cargo metadata`")?;
        let (name, target_dir) = read_metadata(&metadata, &manifest_path)?;
        let workspace_root = metadata["workspace_root"]
            .as_str()
            .map(PathBuf::from)
            // A stub of Cargo in a test leaves it out.
            .unwrap_or_else(|| manifest_path.parent().unwrap_or(Path::new(".")).into());
        Ok(Self {
            manifest_path,
            name,
            workspace_root,
            target_dir,
            release: args.release,
            locked: args.locked,
        })
    }

    /// The folder of the app: the folder of its `Cargo.toml`.
    pub(crate) fn root(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(Path::new("."))
    }

    /// The folder of the static files of the app.
    pub(crate) fn public_dir(&self) -> PathBuf {
        self.root().join("public")
    }

    /// The name of the browser package and of the library file: the package name with `_`.
    pub(crate) fn package(&self) -> String {
        self.name.replace('-', "_")
    }

    fn profile(&self) -> &'static str {
        if self.release { "release" } else { "debug" }
    }

    /// The WebAssembly file that Cargo writes.
    pub(crate) fn wasm_file(&self) -> PathBuf {
        self.target_dir
            .join("wasm32-unknown-unknown")
            .join(self.profile())
            .join(format!("{}.wasm", self.package()))
    }

    /// The folder that the server serves below `/_weave/`.
    pub(crate) fn package_dir(&self) -> PathBuf {
        self.target_dir.join("weave").join(&self.name).join("pkg")
    }

    pub(crate) fn server_binary(&self) -> PathBuf {
        self.target_dir.join(self.profile()).join(format!(
            "{}{}",
            self.name,
            std::env::consts::EXE_SUFFIX
        ))
    }
}

/// Finds the package of the manifest in the output of `cargo metadata`.
fn read_metadata(metadata: &Value, manifest_path: &Path) -> Result<(String, PathBuf)> {
    let target_dir = metadata["target_directory"]
        .as_str()
        .context("`cargo metadata` has no `target_directory`")?;
    let packages = metadata["packages"]
        .as_array()
        .context("`cargo metadata` has no `packages`")?;
    let package = packages
        .iter()
        .find(|package| {
            package["manifest_path"]
                .as_str()
                .is_some_and(|path| Path::new(path) == manifest_path)
        })
        .with_context(|| {
            format!(
                "{} is not a package; give the `Cargo.toml` of the app, not of the workspace",
                manifest_path.display()
            )
        })?;
    let name = package["name"]
        .as_str()
        .context("the package has no name")?;
    Ok((name.to_owned(), PathBuf::from(target_dir)))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::{Project, read_metadata};

    #[test]
    fn metadata_gives_the_name_and_the_target_folder() {
        let metadata = json!({
            "target_directory": "/out",
            "packages": [
                { "name": "other", "manifest_path": "/work/other/Cargo.toml" },
                { "name": "my-app", "manifest_path": "/work/app/Cargo.toml" },
            ],
        });
        let found = read_metadata(&metadata, Path::new("/work/app/Cargo.toml")).ok();
        assert_eq!(found, Some(("my-app".to_owned(), PathBuf::from("/out"))));
        assert!(read_metadata(&metadata, Path::new("/work/Cargo.toml")).is_err());
    }

    #[test]
    fn paths_follow_the_cargo_layout() {
        let project = Project {
            manifest_path: PathBuf::from("/work/app/Cargo.toml"),
            name: "my-app".to_owned(),
            workspace_root: PathBuf::from("/work"),
            target_dir: PathBuf::from("/out"),
            release: false,
            locked: false,
        };
        assert_eq!(project.public_dir(), PathBuf::from("/work/app/public"));
        assert_eq!(
            project.wasm_file(),
            PathBuf::from("/out/wasm32-unknown-unknown/debug/my_app.wasm")
        );
        assert_eq!(
            project.package_dir(),
            PathBuf::from("/out/weave/my-app/pkg")
        );
        assert_eq!(
            project.server_binary(),
            PathBuf::from(format!("/out/debug/my-app{}", std::env::consts::EXE_SUFFIX))
        );
    }

    #[test]
    fn load_and_read_metadata_handle_valid_manifest_and_errors() {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let args = crate::cli::BuildArgs {
            manifest_path: manifest,
            release: true,
            locked: true,
        };
        let project = Project::load(&args).unwrap();
        assert_eq!(project.name, "weave-cli");
        assert_eq!(project.package(), "weave_cli");
        assert!(project.wasm_file().to_string_lossy().contains("release"));
        assert!(project.public_dir().ends_with("public"));

        let missing = crate::cli::BuildArgs {
            manifest_path: PathBuf::from("/no/such/weave/Cargo.toml"),
            release: false,
            locked: false,
        };
        assert!(Project::load(&missing).is_err());

        assert!(read_metadata(&json!({}), Path::new("/a")).is_err());
        assert!(read_metadata(&json!({ "target_directory": "/out" }), Path::new("/a")).is_err());
        assert!(
            read_metadata(
                &json!({ "target_directory": "/out", "packages": [] }),
                Path::new("/a")
            )
            .is_err()
        );
        assert!(
            read_metadata(
                &json!({
                    "target_directory": "/out",
                    "packages": [{ "manifest_path": "/a" }]
                }),
                Path::new("/a")
            )
            .is_err()
        );
    }
}
