//! The size settings of the release build of the browser half (ADR 0035).

use std::ffi::OsString;
use std::path::Path;

use anyhow::Result;

/// What the release build of the browser half gets.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Settings {
    /// The keys of the release profile that the app does not set.
    pub(crate) env: Vec<(&'static str, &'static str)>,
    /// Build the library only as a `cdylib`, so that Cargo runs LTO.
    pub(crate) cdylib_only: bool,
    /// Why LTO is left out, for the user.
    pub(crate) note: Option<&'static str>,
}

/// Finds the settings. `workspace_root` holds the `Cargo.toml` of the
/// workspace, Cargo runs in `cwd`, and `vars` are the environment variables.
pub(crate) fn settings(
    _workspace_root: &Path,
    _cwd: &Path,
    _vars: &[(OsString, OsString)],
) -> Result<Settings> {
    Ok(Settings::default())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::path::PathBuf;

    use super::{Settings, settings};

    const OPT: (&str, &str) = ("CARGO_PROFILE_RELEASE_OPT_LEVEL", "s");
    const LTO: (&str, &str) = ("CARGO_PROFILE_RELEASE_LTO", "fat");
    const UNITS: (&str, &str) = ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1");

    /// A workspace in `ws`, the current folder `ws/apps/demo`, and an empty
    /// `CARGO_HOME` in `home`.
    struct Tree(PathBuf);

    impl Tree {
        fn new(case: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("weave-profile-{case}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("ws/apps/demo")).unwrap();
            fs::create_dir_all(dir.join("home")).unwrap();
            let tree = Self(dir);
            tree.write("ws/Cargo.toml", "[workspace]\n");
            tree
        }

        fn write(&self, path: &str, content: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn try_settings(&self, vars: &[(&str, &str)]) -> anyhow::Result<Settings> {
            let home = self.0.join("home").into_os_string();
            let mut all = vec![(OsString::from("CARGO_HOME"), home)];
            all.extend(vars.iter().map(|(k, v)| (k.into(), v.into())));
            settings(&self.0.join("ws"), &self.0.join("ws/apps/demo"), &all)
        }

        fn settings(&self, vars: &[(&str, &str)]) -> Settings {
            self.try_settings(vars).unwrap()
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn all() -> Settings {
        Settings {
            env: vec![OPT, LTO, UNITS],
            cdylib_only: true,
            note: None,
        }
    }

    #[test]
    fn an_app_without_settings_gets_all_of_them() {
        assert_eq!(Tree::new("none").settings(&[]), all());
    }

    #[test]
    fn a_key_in_the_workspace_manifest_wins() {
        let tree = Tree::new("manifest");
        tree.write("ws/Cargo.toml", "[profile.release]\nopt-level = 3\n");
        assert_eq!(tree.settings(&[]).env, [LTO, UNITS]);
        tree.write("ws/Cargo.toml", "[profile]\nrelease.codegen-units = 16\n");
        assert_eq!(tree.settings(&[]).env, [OPT, LTO]);
        tree.write(
            "ws/Cargo.toml",
            "profile = { release = { opt-level = \"z\", lto = \"thin\", codegen-units = 4 } }\n",
        );
        let found = tree.settings(&[]);
        assert_eq!(found.env, []);
        assert!(found.cdylib_only, "the LTO of the app must run");
    }

    #[test]
    fn a_profile_of_a_member_does_not_count() {
        let tree = Tree::new("member");
        tree.write(
            "ws/apps/demo/Cargo.toml",
            "[profile.release]\nopt-level = 3\nlto = false\ncodegen-units = 16\n",
        );
        assert_eq!(tree.settings(&[]), all());
    }

    #[test]
    fn a_key_in_the_environment_wins() {
        let tree = Tree::new("env");
        let found = tree.settings(&[("CARGO_PROFILE_RELEASE_OPT_LEVEL", "3")]);
        assert_eq!(found.env, [LTO, UNITS]);
        let found = tree.settings(&[("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "8")]);
        assert_eq!(found.env, [OPT, LTO]);
        let found = tree.settings(&[("CARGO_PROFILE_RELEASE_LTO", "thin")]);
        assert_eq!(found.env, [OPT, UNITS]);
        assert!(found.cdylib_only);
    }

    #[test]
    fn lto_turned_off_keeps_the_build_of_today() {
        let tree = Tree::new("lto-off");
        for value in ["false", "\"off\"", "\"n\"", "\"no\""] {
            tree.write(
                "ws/Cargo.toml",
                &format!("[profile.release]\nlto = {value}\n"),
            );
            let found = tree.settings(&[]);
            assert_eq!(found.env, [OPT, UNITS], "{value}");
            assert!(!found.cdylib_only, "{value}");
        }
        tree.write("ws/Cargo.toml", "[workspace]\n");
        // An empty variable is harmless without LTO, and fails with it.
        for value in ["off", "false", ""] {
            let found = tree.settings(&[("CARGO_PROFILE_RELEASE_LTO", value)]);
            assert_eq!(found.env, [OPT, UNITS], "{value:?}");
            assert!(!found.cdylib_only, "{value:?}");
        }
    }

    #[test]
    fn lto_comes_from_the_place_that_cargo_takes_it_from() {
        let tree = Tree::new("order");
        tree.write("ws/Cargo.toml", "[profile.release]\nlto = false\n");
        tree.write("home/config.toml", "[profile.release]\nlto = true\n");
        assert!(
            tree.settings(&[]).cdylib_only,
            "a config beats the manifest"
        );
        tree.write("ws/.cargo/config.toml", "[profile.release]\nlto = false\n");
        assert!(!tree.settings(&[]).cdylib_only, "a folder beats the home");
        tree.write(
            "ws/apps/demo/.cargo/config.toml",
            "[profile.release]\nlto = true\n",
        );
        assert!(tree.settings(&[]).cdylib_only, "the closer folder wins");
        let found = tree.settings(&[("CARGO_PROFILE_RELEASE_LTO", "off")]);
        assert!(!found.cdylib_only, "the environment beats the files");
    }

    #[test]
    fn keys_in_the_config_files_of_cargo_win() {
        for (case, path) in [
            ("cwd", "ws/apps/demo/.cargo/config.toml"),
            ("parent", "ws/.cargo/config.toml"),
            ("above", ".cargo/config.toml"),
            ("legacy", "ws/.cargo/config"),
            ("home", "home/config.toml"),
            ("home-legacy", "home/config"),
        ] {
            let tree = Tree::new(&format!("config-{case}"));
            tree.write(path, "[profile.release]\nopt-level = 2\n");
            assert_eq!(tree.settings(&[]).env, [LTO, UNITS], "{case}");
        }
    }

    #[test]
    fn a_folder_of_the_workspace_that_is_not_above_the_current_one_does_not_count() {
        let tree = Tree::new("sibling");
        tree.write(
            "ws/apps/other/.cargo/config.toml",
            "[profile.release]\nopt-level = 2\n",
        );
        assert_eq!(tree.settings(&[]), all());
    }

    #[test]
    fn config_wins_over_config_toml_in_one_folder() {
        let tree = Tree::new("both");
        tree.write("ws/.cargo/config", "[build]\n");
        tree.write(
            "ws/.cargo/config.toml",
            "[profile.release]\nopt-level = 2\n",
        );
        assert_eq!(tree.settings(&[]), all());
    }

    #[test]
    fn keys_of_included_files_win() {
        let tree = Tree::new("include");
        tree.write(
            "ws/.cargo/config.toml",
            "include = [\"size.toml\", { path = \"gone.toml\", optional = true }]\n",
        );
        tree.write(
            "ws/.cargo/size.toml",
            "include = [\"deep/units.toml\"]\n[profile.release]\nopt-level = 2\n",
        );
        tree.write(
            "ws/.cargo/deep/units.toml",
            "[profile.release]\ncodegen-units = 8\n",
        );
        assert_eq!(tree.settings(&[]).env, [LTO]);
    }

    #[test]
    fn the_including_file_and_the_later_include_win() {
        let tree = Tree::new("include-order");
        tree.write("ws/.cargo/on.toml", "[profile.release]\nlto = true\n");
        tree.write("ws/.cargo/off.toml", "[profile.release]\nlto = false\n");
        tree.write(
            "ws/.cargo/config.toml",
            "include = [\"off.toml\", \"on.toml\"]\n",
        );
        assert!(tree.settings(&[]).cdylib_only);
        tree.write(
            "ws/.cargo/config.toml",
            "include = [\"on.toml\"]\n[profile.release]\nlto = false\n",
        );
        assert!(!tree.settings(&[]).cdylib_only);
    }

    #[test]
    fn a_relative_cargo_home_and_the_home_folder_count() {
        let tree = Tree::new("cargo-home");
        tree.write(
            "ws/apps/demo/rel/config.toml",
            "[profile.release]\nopt-level = 2\n",
        );
        tree.write(
            "user/.cargo/config.toml",
            "[profile.release]\ncodegen-units = 2\n",
        );
        let cwd = tree.0.join("ws/apps/demo");
        let root = tree.0.join("ws");
        let vars = [(OsString::from("CARGO_HOME"), OsString::from("rel"))];
        assert_eq!(settings(&root, &cwd, &vars).unwrap().env, [LTO, UNITS]);
        let user = tree.0.join("user").into_os_string();
        for empty in [None, Some(("CARGO_HOME".into(), OsString::new()))] {
            let mut vars = vec![(OsString::from("HOME"), user.clone())];
            vars.extend(empty);
            assert_eq!(settings(&root, &cwd, &vars).unwrap().env, [OPT, LTO]);
        }
    }

    #[test]
    fn settings_of_other_profiles_and_packages_do_not_count() {
        let tree = Tree::new("other");
        tree.write(
            "ws/Cargo.toml",
            "[profile.dev]\nopt-level = 1\n[profile.release.package.demo]\nopt-level = 3\n\
             [profile.release.package.\"*\"]\ncodegen-units = 16\n\
             [profile.release.build-override]\nopt-level = 3\n\
             [profile.web]\ninherits = \"release\"\nlto = false\n",
        );
        assert_eq!(tree.settings(&[]), all());
    }

    #[test]
    fn a_config_file_in_toml_1_1_is_read() {
        let tree = Tree::new("toml11");
        tree.write(
            "ws/.cargo/config.toml",
            "\u{feff}profile = { release = {\n  opt-level = 2,\n} }\n",
        );
        assert_eq!(tree.settings(&[]).env, [LTO, UNITS]);
    }

    #[test]
    fn a_file_that_cannot_be_read_stops_the_build_and_is_named() {
        let tree = Tree::new("invalid");
        tree.write("ws/.cargo/config.toml", "[profile\n");
        let error = format!("{:#}", tree.try_settings(&[]).unwrap_err());
        assert!(error.contains("config.toml"), "{error}");
    }

    #[test]
    fn flags_that_cannot_go_with_lto_leave_it_out() {
        let tree = Tree::new("flags");
        let check = |found: Settings, what: &str| {
            assert_eq!(found.env, [OPT, UNITS], "{what}");
            assert!(!found.cdylib_only, "{what}");
            assert!(found.note.is_some(), "{what}");
        };
        for (name, value) in [
            ("RUSTFLAGS", "-C embed-bitcode=no"),
            ("RUSTFLAGS", "-Cprefer-dynamic"),
            ("CARGO_ENCODED_RUSTFLAGS", "-C\u{1f}embed-bitcode=no"),
            ("CARGO_BUILD_RUSTFLAGS", "-Cembed-bitcode=false"),
            (
                "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS",
                "-C prefer-dynamic=yes",
            ),
        ] {
            check(tree.settings(&[(name, value)]), value);
        }
        for config in [
            "[build]\nrustflags = [\"-C\", \"embed-bitcode=no\"]\n",
            "[target.wasm32-unknown-unknown]\nrustflags = \"-Cprefer-dynamic\"\n",
            "[target.'cfg(target_arch = \"wasm32\")']\nrustflags = [\"-Cembed-bitcode=n\"]\n",
        ] {
            tree.write("ws/.cargo/config.toml", config);
            check(tree.settings(&[]), config);
        }
        // Also when the app asks for LTO, which today's build leaves out.
        tree.write("ws/Cargo.toml", "[profile.release]\nlto = true\n");
        assert!(!tree.settings(&[]).cdylib_only);
    }

    #[test]
    fn flags_that_can_go_with_lto_change_nothing() {
        let tree = Tree::new("harmless");
        let found = tree.settings(&[(
            "RUSTFLAGS",
            "-C embed-bitcode=yes -C prefer-dynamic=no -C target-feature=+simd128",
        )]);
        assert_eq!(found, all());
    }
}
