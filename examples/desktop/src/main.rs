//! A native macOS app: weave signals hold the state, Surface draws the UI.
//!
//! It is a member of the root workspace. Run it from the root of the repository:
//! `cargo run -p desktop`

#[cfg(target_os = "macos")]
mod ui;

#[cfg(target_os = "macos")]
fn main() -> Result<(), surface_platform::HostError> {
    use std::{cell::RefCell, rc::Rc};
    use surface_app::Runtime;
    use surface_platform::{HostConfig, HostError, Options, run_with_host_config};

    let options = Options {
        width: 480,
        height: 320,
        ..Options::default()
    };
    run_with_host_config(HostConfig::new(options), |wake, _| {
        let app = ui::app(move || wake.wake());
        let runtime = Runtime::new(app).map_err(|error| HostError::new(error.to_string()))?;
        Ok(Rc::new(RefCell::new(runtime)))
    })
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The desktop example requires macOS.");
}
