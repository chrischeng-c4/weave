//! What the CLI knows about the app: its name and where Cargo puts its output.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::cli::BuildArgs;

#[derive(Clone)]
pub(crate) struct Project {
    pub(crate) manifest_path: PathBuf,
    /// The package name, as in `Cargo.toml`.
    pub(crate) name: String,
    /// The library target of the package. `None` when `cargo metadata` lists none.
    pub(crate) library: Option<Library>,
    /// The binary of the package that is the server. `None` when the package has
    /// no binary, or several and none is named like the package.
    pub(crate) binary: Option<String>,
    /// The folder of the `Cargo.toml` of the workspace.
    pub(crate) workspace_root: PathBuf,
    pub(crate) target_dir: PathBuf,
    pub(crate) release: bool,
    pub(crate) locked: bool,
}

/// The library target of an app. Cargo names the WebAssembly file of the library after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Library {
    /// The name of the target: `[lib] name`, or the package name with `_`.
    pub(crate) name: String,
    /// Whether `crate-type` of the library has `cdylib`.
    pub(crate) cdylib: bool,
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
        let package = read_metadata(&metadata, &manifest_path)?;
        let workspace_root = metadata["workspace_root"]
            .as_str()
            .map(PathBuf::from)
            // A stub of Cargo in a test leaves it out.
            .unwrap_or_else(|| manifest_path.parent().unwrap_or(Path::new(".")).into());
        Ok(Self {
            manifest_path,
            name: package.name,
            library: package.library,
            binary: package.binary,
            workspace_root,
            target_dir: package.target_dir,
            release: args.release,
            locked: args.locked,
        })
    }

    /// Stops before Cargo runs when the library cannot give a WebAssembly file.
    /// Cargo writes one only for a `cdylib`. A release build adds it when the
    /// size settings apply (`cdylib_only`, ADR 0035).
    pub(crate) fn check_library(&self, cdylib_only: bool) -> Result<()> {
        match &self.library {
            Some(library) if !library.cdylib && !cdylib_only => bail!(
                "the library `{}` is not a `cdylib`, so Cargo writes no `.wasm` file for it. \
                 Set `crate-type = [\"cdylib\", \"rlib\"]` under `[lib]` in `Cargo.toml`",
                library.name
            ),
            _ => Ok(()),
        }
    }

    /// The folder of the app: the folder of its `Cargo.toml`.
    pub(crate) fn root(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(Path::new("."))
    }

    /// The folder of the static files of the app.
    pub(crate) fn public_dir(&self) -> PathBuf {
        self.root().join("public")
    }

    /// The name of the browser package and of its files: the package name with `_`.
    pub(crate) fn package(&self) -> String {
        self.name.replace('-', "_")
    }

    /// The name of the library. Cargo names its WebAssembly file after it.
    pub(crate) fn library_name(&self) -> String {
        self.library
            .as_ref()
            .map_or_else(|| self.package(), |library| library.name.clone())
    }

    fn profile(&self) -> &'static str {
        if self.release { "release" } else { "debug" }
    }

    /// The WebAssembly file that Cargo writes.
    pub(crate) fn wasm_file(&self) -> PathBuf {
        self.target_dir
            .join("wasm32-unknown-unknown")
            .join(self.profile())
            .join(format!("{}.wasm", self.library_name()))
    }

    /// The folder that the server serves below `/_weave/`.
    pub(crate) fn package_dir(&self) -> PathBuf {
        self.target_dir.join("weave").join(&self.name).join("pkg")
    }

    pub(crate) fn server_binary(&self) -> PathBuf {
        let name = self.binary.as_deref().unwrap_or(&self.name);
        self.target_dir
            .join(self.profile())
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }
}

/// The kinds of a target that is the library of a package.
const LIBRARY_KINDS: [&str; 5] = ["lib", "rlib", "dylib", "cdylib", "staticlib"];

/// Whether the target of `cargo metadata` has one of the kinds.
fn has_kind(target: &Value, kinds: &[&str]) -> bool {
    target["kind"].as_array().is_some_and(|list| {
        list.iter()
            .any(|kind| kinds.iter().any(|wanted| kind.as_str() == Some(wanted)))
    })
}

/// What the CLI needs of one package, from the output of `cargo metadata`.
#[derive(Debug, PartialEq, Eq)]
struct Package {
    name: String,
    target_dir: PathBuf,
    library: Option<Library>,
    binary: Option<String>,
}

/// Finds the package of the manifest in the output of `cargo metadata`.
fn read_metadata(metadata: &Value, manifest_path: &Path) -> Result<Package> {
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
    // A stub of Cargo in a test leaves the targets out.
    let targets: &[Value] = package["targets"].as_array().map_or(&[], Vec::as_slice);
    let library = targets
        .iter()
        .find(|target| has_kind(target, &LIBRARY_KINDS))
        .and_then(|target| {
            Some(Library {
                name: target["name"].as_str()?.replace('-', "_"),
                cdylib: has_kind(target, &["cdylib"]),
            })
        });
    let binaries: Vec<&str> = targets
        .iter()
        .filter(|target| has_kind(target, &["bin"]))
        .filter_map(|target| target["name"].as_str())
        .collect();
    let binary = if binaries.contains(&name) {
        Some(name.to_owned())
    } else {
        match binaries.as_slice() {
            [only] => Some((*only).to_owned()),
            _ => None,
        }
    };
    Ok(Package {
        name: name.to_owned(),
        target_dir: PathBuf::from(target_dir),
        library,
        binary,
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};

    use super::{Library, Package, Project, read_metadata};

    #[test]
    fn metadata_gives_the_name_and_the_target_folder() {
        let metadata = json!({
            "target_directory": "/out",
            "packages": [
                { "name": "other", "manifest_path": "/work/other/Cargo.toml" },
                { "name": "my-app", "manifest_path": "/work/app/Cargo.toml" },
            ],
        });
        let found = read_metadata(&metadata, Path::new("/work/app/Cargo.toml")).unwrap();
        assert_eq!(found.name, "my-app");
        assert_eq!(found.target_dir, PathBuf::from("/out"));
        assert!(read_metadata(&metadata, Path::new("/work/Cargo.toml")).is_err());
    }

    /// A target of `cargo metadata`.
    fn target(name: &str, kind: &[&str]) -> Value {
        json!({ "name": name, "kind": kind, "crate_types": kind })
    }

    /// The package `my-app` with these targets, in a workspace with another package
    /// that has a library of its own.
    fn package_of(targets: Value) -> Package {
        let metadata = json!({
            "target_directory": "/out",
            "packages": [
                {
                    "name": "other",
                    "manifest_path": "/work/other/Cargo.toml",
                    "targets": [target("other_lib", &["cdylib"])],
                },
                { "name": "my-app", "manifest_path": "/work/app/Cargo.toml", "targets": targets },
            ],
        });
        read_metadata(&metadata, Path::new("/work/app/Cargo.toml")).unwrap()
    }

    #[test]
    fn the_library_and_the_binary_are_those_of_the_package() {
        let found = package_of(json!([
            target("shop", &["cdylib", "rlib"]),
            target("my-app", &["bin"])
        ]));
        assert_eq!(
            found.library,
            Some(Library {
                name: "shop".to_owned(),
                cdylib: true
            })
        );
        assert_eq!(found.binary.as_deref(), Some("my-app"));
    }

    #[test]
    fn a_library_without_a_name_of_its_own_is_the_package_name_with_underscores() {
        let found = package_of(json!([target("my_app", &["lib"])]));
        assert_eq!(
            found.library,
            Some(Library {
                name: "my_app".to_owned(),
                cdylib: false
            })
        );
    }

    #[test]
    fn an_rlib_is_not_a_cdylib() {
        let found = package_of(json!([target("shop", &["rlib"])]));
        assert_eq!(
            found.library,
            Some(Library {
                name: "shop".to_owned(),
                cdylib: false
            })
        );
    }

    #[test]
    fn the_only_binary_is_the_server_and_several_need_the_name_of_the_package() {
        assert_eq!(
            package_of(json!([target("x", &["bin"])])).binary.as_deref(),
            Some("x")
        );
        assert_eq!(
            package_of(json!([target("a", &["bin"]), target("b", &["bin"])])).binary,
            None
        );
    }

    #[test]
    fn a_package_without_targets_has_no_library_and_no_binary() {
        // A stub of Cargo in a test leaves the targets out.
        let found = package_of(Value::Null);
        assert_eq!(found.library, None);
        assert_eq!(found.binary, None);
    }

    /// An app in `/work/app` with no library or binary of its own.
    fn sample() -> Project {
        Project {
            manifest_path: PathBuf::from("/work/app/Cargo.toml"),
            name: "my-app".to_owned(),
            library: None,
            binary: None,
            workspace_root: PathBuf::from("/work"),
            target_dir: PathBuf::from("/out"),
            release: false,
            locked: false,
        }
    }

    #[test]
    fn paths_follow_the_cargo_layout() {
        let mut project = sample();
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

        // The names of Cargo: the library names the WebAssembly file, the binary the server.
        // The browser package keeps the name of the package.
        project.library = Some(Library {
            name: "shop".to_owned(),
            cdylib: true,
        });
        project.binary = Some("server-x".to_owned());
        assert_eq!(
            project.wasm_file(),
            PathBuf::from("/out/wasm32-unknown-unknown/debug/shop.wasm")
        );
        assert_eq!(
            project.package_dir(),
            PathBuf::from("/out/weave/my-app/pkg")
        );
        assert_eq!(
            project.server_binary(),
            PathBuf::from(format!(
                "/out/debug/server-x{}",
                std::env::consts::EXE_SUFFIX
            ))
        );
    }

    #[test]
    fn a_library_that_is_not_a_cdylib_stops_before_cargo_unless_the_build_adds_one() {
        let mut project = sample();
        assert!(
            project.check_library(false).is_ok(),
            "no library in the metadata"
        );
        project.library = Some(Library {
            name: "shop".to_owned(),
            cdylib: false,
        });
        let message = project.check_library(false).unwrap_err().to_string();
        assert!(message.contains("`shop`"), "{message}");
        assert!(message.contains("crate-type"), "{message}");
        assert!(
            project.check_library(true).is_ok(),
            "a release build adds the cdylib"
        );
        project.library = Some(Library {
            name: "shop".to_owned(),
            cdylib: true,
        });
        assert!(project.check_library(false).is_ok());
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
