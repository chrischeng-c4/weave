//! The HTTP server of an app.

use std::io;

use crate::app::App;

fn bind_address() -> String {
    std::env::var("WEAVE_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_owned())
}

/// Serves the app until the process stops.
///
/// The address comes from `WEAVE_ADDR`, or is `127.0.0.1:3000`. For TLS,
/// graceful shutdown or other middleware, use [`App::into_router`] and serve
/// the router yourself.
///
/// It has no limit for the time that a client takes to send a request. Put a
/// proxy in front of a public server.
///
/// When `WEAVE_DEV_BUILD` is set, the app runs in the development mode. See
/// [`App::dev`]. `weave dev` sets the variable.
///
/// When `WEAVE_STATIC_DIR` is set, it does not serve: it writes the pages
/// into that folder with [`App::export`] and returns. `weave build --static`
/// sets the variable.
///
/// # Errors
///
/// Returns the error when the address cannot be bound or the server fails, or
/// when the static export fails. Each problem of an export is written to the
/// standard error stream first.
pub async fn serve(mut app: App) -> io::Result<()> {
    if let Some(dir) = std::env::var_os("WEAVE_STATIC_DIR").filter(|dir| !dir.is_empty()) {
        return app.export(dir).await.map_err(|error| {
            let problems = error.problems();
            for problem in problems {
                eprintln!("weave: export: {problem}");
            }
            io::Error::other(format!(
                "the static export failed with {} problem(s)",
                problems.len()
            ))
        });
    }
    if let Ok(build) = std::env::var("WEAVE_DEV_BUILD") {
        app = app.dev(&build);
    }
    let address = bind_address();
    let listener = tokio::net::TcpListener::bind(&address).await?;
    let address = listener.local_addr()?;
    eprintln!("weave: listening on http://{address}");
    axum::serve(listener, app.into_router()).await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::serve;
    use crate::app::App;

    #[tokio::test]
    async fn serve_binds_ephemeral_port_with_dev_build_and_rejects_bad_addr() {
        use std::process::Command;

        // Exercise process configuration without mutating other tests' environment.
        const CHILD: &str = "WEAVE_SERVE_TEST_CHILD";
        match std::env::var(CHILD).as_deref() {
            Ok("default") => assert_eq!(super::bind_address(), "127.0.0.1:3000"),
            Ok("dev") => {
                let running =
                    tokio::time::timeout(Duration::from_millis(250), serve(App::new())).await;
                assert!(running.is_err(), "the server stopped early: {running:?}");
            }
            Ok("invalid") => assert!(serve(App::new()).await.is_err()),
            _ => {
                for mode in ["default", "dev", "invalid"] {
                    let mut child = Command::new(std::env::current_exe().unwrap());
                    child
                        .env(CHILD, mode)
                        .env_remove("WEAVE_ADDR")
                        .env_remove("WEAVE_DEV_BUILD");
                    if mode == "dev" {
                        child
                            .env("WEAVE_ADDR", "127.0.0.1:0")
                            .env("WEAVE_DEV_BUILD", "dev-1");
                    } else if mode == "invalid" {
                        child.env("WEAVE_ADDR", "127.0.0.1:99999");
                    }
                    let out = child.args(["--exact", "serve::tests::serve_binds_ephemeral_port_with_dev_build_and_rejects_bad_addr", "--nocapture"]).output().unwrap();
                    assert!(out.status.success(), "{out:?}");
                    assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
                    if mode == "dev" {
                        assert!(
                            String::from_utf8_lossy(&out.stderr)
                                .contains("listening on http://127.0.0.1:")
                        );
                    }
                }
            }
        }
    }
}
