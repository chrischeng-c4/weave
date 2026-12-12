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
//! # Threads
//!
//! Signals belong to the UI thread. A signal handle is `Send`, so the compiler
//! lets a thread take one, but a read or write there panics or reaches another
//! signal. A thread returns data through a [`Sender`], and the function given to
//! [`Setup::sender`] writes the signals on the UI thread.
//!
//! [Surface]: https://github.com/faberline/surface

mod app;
mod sender;

pub use app::{Action, Setup, WeaveApp, action};
pub use sender::Sender;
