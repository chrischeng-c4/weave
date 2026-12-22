//! Experimental: weave signals as the state of a [Surface] native app.
//!
//! [`WeaveApp`] implements `surface_app::Application`, so an app does not. A
//! setup function makes the signals and returns a view function. The view
//! function reads the signals and returns a `surface_app::View`. A control
//! holds an [`Action`] that writes signals.
//!
//! ```
//! use surface::{Node, Role};
//! use surface_app::{Runtime, View};
//! use weave_desktop::{WeaveApp, action};
//! use weave_reactive::signal;
//!
//! let app = WeaveApp::new(
//!     || {}, // the window host's wake handle goes here
//!     |_| {
//!         let (count, set_count) = signal(0);
//!         move || {
//!             let label = format!("count {}", count.get());
//!             View::new(Node::new(Role::Button, label).id("add"))
//!                 .on_press(action(move || set_count.update(|n| *n += 1)))
//!         }
//!     },
//! );
//! let mut runtime = Runtime::new(app)?;
//! runtime.activate("add")?;
//! # Ok::<(), surface_app::AppError>(())
//! ```
//!
//! # Hooks
//!
//! `setup` can register more than the view. Each registration is optional.
//!
//! - [`Setup::title_from`]: a title that follows the state.
//! - [`Setup::attach_queue`]: the message queue of the runtime.
//! - [`Setup::after_change`]: code that runs after each action and each wake.
//! - [`Setup::wake_on_redraw`]: holds each wake until the next frame, for a
//!   state that changes many times a second.
//! - [`Setup::viewport_changed`], [`Setup::cell_grid_fit_changed`],
//!   [`Setup::node_geometry_changed`], [`Setup::close_requested`],
//!   [`Setup::shortcuts`], [`Setup::on_appearance_changed`],
//!   [`Setup::on_display_contrast_changed`], [`Setup::text_scale_from`],
//!   [`Setup::on_cancel_transient`] and [`Setup::animation_frame`]: hooks of
//!   `surface_app::Application`.
//!
//! [`WeaveApp::with_state`] returns a value of `setup` to the caller.
//!
//! # Timers, loads and writes
//!
//! `timeout`, `interval`, `debounce`, `load`, `write` and `write_each` of
//! `weave-async` work in `setup`, an [`Action`], a hook and a receiver. A timer
//! that is due and an answer that is there wake the app, and build the view as
//! a message of a thread does. The end of the app drops them.
//!
//! # Tests
//!
//! [`testing::Harness`] runs an app with its wakes and no window.
//! [`testing::Harness::advance`] lets the time of its timers pass.
//!
//! # Threads
//!
//! Signals belong to the UI thread and their handles are neither `Send` nor
//! `Sync`. A thread returns data through a [`Sender`], keeps only the newest
//! value with a [`LatestSender`], or merges notices with a [`Notifier`]. The
//! receiver registered on [`Setup`] writes the signals on the UI thread inside
//! a reactive batch.
//!
//! # The Surface source
//!
//! An app uses the Surface types next to this crate. It must name each Surface
//! crate with the git URL `https://github.com/chrischeng-c4/surface` and with the
//! same `rev` as Weave. With another form of the URL, or another revision,
//! Cargo builds two copies of Surface, and the types of one do not match the
//! types of the other.
//!
//! [Surface]: https://github.com/chrischeng-c4/surface

mod app;
mod driver;
mod latest;
mod notifier;
mod sender;
mod setup;
pub mod testing;

pub use app::{Action, WeaveApp, action};
pub use latest::LatestSender;
pub use notifier::Notifier;
pub use sender::{Inbox, Sender};
pub use setup::Setup;
