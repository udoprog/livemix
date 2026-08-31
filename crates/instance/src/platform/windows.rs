//! Finding out whether livemix is already running, on Windows.

use anyhow::{Context, Result};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};

use crate::Reload;

/// What this process is holding: the pipe nobody else could create.
pub(crate) struct Primary {
    server: NamedPipeServer,
    name: String,
}

/// Where a livemix with this identity listens.
fn path(id: &str) -> String {
    format!(r"\\.\pipe\livemix-{id}")
}

pub(crate) async fn acquire(id: &str) -> Option<Primary> {
    let name = path(id);

    match ClientOptions::new().open(&name) {
        Ok(_) => {
            tracing::debug!("Another livemix is running; handed this launch over");
            return None;
        }
        Err(error) => {
            tracing::debug!("No livemix answered {name}: {error}");
        }
    }

    match ServerOptions::new().first_pipe_instance(true).create(&name) {
        Ok(server) => Some(Primary { server, name }),
        Err(error) => {
            tracing::debug!("Could not claim {name}: {error}");

            match ClientOptions::new().open(&name) {
                Ok(_) => {
                    tracing::debug!("Handed this launch to the livemix that won the race");
                    None
                }
                Err(error) => {
                    tracing::warn!("Could not claim or reach {name}: {error}");
                    Some(Primary {
                        server: ServerOptions::new()
                            .create(path(&format!("{id}-unclaimed")))
                            .ok()?,
                        name,
                    })
                }
            }
        }
    }
}

/// Answer launches until the pipe goes, calling `activated` for each.
async fn accept(
    mut server: NamedPipeServer,
    name: &str,
    mut activated: impl FnMut(),
) -> Result<()> {
    tracing::debug!("Listening for other launches on {name}");

    loop {
        server
            .connect()
            .await
            .with_context(|| format!("waiting for another launch on {name}"))?;

        let next = ServerOptions::new()
            .create(name)
            .with_context(|| format!("making the next listener on {name}"))?;

        let taken = std::mem::replace(&mut server, next);
        drop(taken);

        activated();
    }
}

pub(crate) async fn serve(primary: Primary, url: String) -> Result<()> {
    let Primary { server, name } = primary;

    accept(server, &name, || crate::activated(&url)).await
}

pub(crate) async fn reload_services() -> Reload {
    Reload::NoBus
}

#[cfg(test)]
mod tests {
    use tokio::net::windows::named_pipe::ClientOptions;

    use super::{acquire, path};

    /// Two identities do not collide, so a livemix told to be a separate instance
    /// really is one.
    #[test]
    fn an_identity_names_its_own_pipe() {
        assert_ne!(path("livemix"), path("livemix-test"));
        assert!(path("livemix").starts_with(r"\\.\pipe\"));
    }

    /// **The first launch claims it and the second hands over.**
    #[tokio::test]
    async fn the_second_launch_hands_itself_over() {
        let id = "livemix-instance-test";

        let first = acquire(id).await;
        assert!(first.is_some(), "the first launch should have claimed it");

        let second = acquire(id).await;
        assert!(
            second.is_none(),
            "the second launch should have handed itself over"
        );

        drop(first);

        let third = acquire(id).await;
        assert!(
            third.is_some(),
            "a launch after the first one closed should have claimed it"
        );
    }

    /// **Answering one launch must not stop livemix hearing the next.**
    #[tokio::test]
    async fn a_second_launch_is_still_heard_after_the_first() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use super::accept;

        let id = "livemix-instance-serve-test";
        let name = path(id);

        let primary = acquire(id).await.expect("the pipe should have been free");
        let seen = Arc::new(AtomicUsize::new(0));

        let counted = seen.clone();
        let listening = name.clone();

        let serving = tokio::spawn(async move {
            accept(primary.server, &listening, move || {
                counted.fetch_add(1, Ordering::SeqCst);
            })
            .await
        });

        for launch in 0..2 {
            let mut connected = false;

            for _ in 0..100 {
                if ClientOptions::new().open(&name).is_ok() {
                    connected = true;
                    break;
                }

                tokio::task::yield_now().await;
            }

            assert!(connected, "launch {launch} could not reach the mixer");

            for _ in 0..100 {
                if seen.load(Ordering::SeqCst) > launch {
                    break;
                }

                tokio::task::yield_now().await;
            }
        }

        assert_eq!(
            seen.load(Ordering::SeqCst),
            2,
            "both launches should have been answered"
        );

        serving.abort();
    }
}
