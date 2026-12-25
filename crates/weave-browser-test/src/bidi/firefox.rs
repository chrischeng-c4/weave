//! The Firefox process: where it is and how it starts.

use std::process::Command;

use crate::process::{Process, Program, new_profile};
use crate::slots::{self, Slot};

const PROGRAM: Program = Program {
    variable: "WEAVE_FIREFOX",
    names: &["firefox"],
    apps: &["/Applications/Firefox.app/Contents/MacOS/firefox"],
    missing: "no Firefox found. Install Firefox",
};

/// The settings of the profile.
///
/// - Under a strict policy the request for `/favicon.ico` is a violation.
/// - A test needs only the server under test. Firefox loads settings, lists and
///   a part of itself from Mozilla in the first seconds. The first address is
///   the one that Firefox knows as "no server". After about 20 seconds it loads
///   the plugins for videos, also from other companies.
/// - A link to a new tab must not take the focus from the tab of the test.
/// - A reload of the answer to a form asks a person first. Nobody is there.
const SETTINGS: &str = r#"user_pref("browser.chrome.site_icons", false);
user_pref("services.settings.server", "data:,#remote-settings-dummy/v1");
user_pref("browser.newtabpage.trainhopAddon.xpiBaseURL", "data:,");
user_pref("media.gmp-manager.updateEnabled", false);
user_pref("browser.tabs.loadDivertedInBackground", true);
user_pref("dom.confirm_repost.testing.always_accept", true);
"#;

/// Starts a headless Firefox with a new, empty profile. It returns the address
/// of its BiDi socket.
pub(super) async fn launch() -> (Process, String) {
    let program = PROGRAM
        .find_here()
        .unwrap_or_else(|problem| panic!("{problem}"));
    // Before the profile: a program that ends while it waits leaves nothing.
    let slot = Slot::acquire(&slots::folder(), slots::limit_here()).await;
    let folder = new_profile();
    // Firefox writes to the home folder also when it has a profile. It does
    // not start when it cannot, and it must not touch the one of the user.
    let home = folder.join("home");
    let profile = folder.join("profile");
    // macOS makes a missing `Downloads` with a rule that nobody can delete it,
    // and then the folder of this browser stays.
    let downloads = home.join("Downloads");
    let support = home.join("Library/Application Support");
    for new in [&downloads, &support, &profile] {
        std::fs::create_dir_all(new).expect("a new folder in the profile");
    }
    std::fs::write(profile.join("user.js"), SETTINGS).expect("the settings of the profile");
    let mut command = Command::new(&program);
    command
        .args(["--headless", "--no-remote", "--remote-debugging-port", "0"])
        .arg("--profile")
        .arg(&profile)
        .arg("about:blank")
        .env("HOME", &home)
        .env("CFFIXED_USER_HOME", &home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_CACHE_HOME")
        .env_remove("XDG_DATA_HOME")
        .env("MOZ_CRASHREPORTER_DISABLE", "1")
        // Without it Firefox does not take another server for its settings.
        .env("MOZ_REMOTE_SETTINGS_DEVTOOLS", "1")
        // The window around the page can give the page the focus. BiDi has no
        // command for it.
        .env("MOZ_REMOTE_ALLOW_SYSTEM_ACCESS", "1");
    let (browser, address) = Process::start(
        command,
        &program,
        folder,
        "WebDriver BiDi listening on ",
        slot,
    )
    .await;
    (browser, format!("{address}/session"))
}

#[cfg(test)]
mod tests {
    use super::PROGRAM;

    #[test]
    fn without_firefox_the_message_names_the_variable() {
        let problem = PROGRAM
            .find(None, Some("/no/such/folder".into()), &[])
            .unwrap_err();
        assert!(problem.contains("no Firefox found"), "{problem}");
        assert!(problem.contains("WEAVE_FIREFOX"), "{problem}");
    }
}
