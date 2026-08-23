//! Finding out whether livemix is already running, on Windows.
//!
//! **A named pipe answers both halves of the question at once.** Whether another
//! livemix is running and how to talk to it are the same fact here: if connecting
//! to `\\.\pipe\livemix-<id>` succeeds then somebody is listening, and the
//! connection just made is how they are asked to show themselves. A mutex would
//! answer the first half and leave the second unsolved.
//!
//! # The race is Windows' to lose, not ours
//!
//! Two launches at the same instant can both fail to connect and both go on to
//! create the pipe. `FIRST_PIPE_INSTANCE` is what settles it: exactly one
//! `create` succeeds and the other is refused, and the loser then does what it
//! would have done anyway — connects to the winner and hands its launch over.
//! Nothing here needs a lock of its own.
//!
//! # What is sent is nothing
//!
//! An activation carries no argument. A second launch means "show me the mixer",
//! which is the only thing it can mean, so connecting *is* the message and the
//! pipe carries no bytes at all. What that activation does is
//! [`crate::activated`]'s to decide, not a backend's.

use anyhow::{Context, Result};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};

use crate::Reload;

/// What this process is holding: the pipe nobody else could create.
pub(crate) struct Primary {
    server: NamedPipeServer,
    name: String,
}

/// Where a livemix with this identity listens.
///
/// Under `\\.\pipe\` and named after the instance id, so two livemixes told to be
/// different instances do not find each other — which is what `--db` beside a
/// different id is for.
fn path(id: &str) -> String {
    format!(r"\\.\pipe\livemix-{id}")
}

pub(crate) async fn acquire(id: &str) -> Option<Primary> {
    let name = path(id);

    // Asked first, because the common case for a *second* launch is that there is
    // something to hand over to, and the common case for the first is that this
    // fails immediately.
    match ClientOptions::new().open(&name) {
        Ok(_) => {
            // Connecting is the whole message; see the module documentation. The
            // pipe is dropped here, which is what the server sees as the end of
            // the activation.
            tracing::debug!("Another livemix is running; handed this launch over");
            return None;
        }
        Err(error) => {
            tracing::debug!("No livemix answered {name}: {error}");
        }
    }

    // Nobody answered, so this process is the one. `FIRST_PIPE_INSTANCE` is what
    // makes that a claim rather than an assumption.
    match ServerOptions::new().first_pipe_instance(true).create(&name) {
        Ok(server) => Some(Primary { server, name }),
        Err(error) => {
            // Lost the race to another launch that got here between the two calls
            // above. Try once more to hand over, and start anyway if even that
            // fails — a second mixer is better than none, and the port bind is
            // what refuses it if it should be refused.
            tracing::debug!("Could not claim {name}: {error}");

            match ClientOptions::new().open(&name) {
                Ok(_) => {
                    tracing::debug!("Handed this launch to the livemix that won the race");
                    None
                }
                Err(error) => {
                    tracing::warn!("Could not claim or reach {name}: {error}");
                    Some(Primary {
                        // Nothing to serve on, so serve on a pipe of a name
                        // nobody looks for rather than failing to start.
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
///
/// Split from [`serve`] so the part that is easy to get wrong — keeping
/// something listening across an activation — can be tested without a browser
/// window opening for every case it covers.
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

        // **The next listener is made before this one is answered.** A named pipe
        // instance serves one client and is spent once taken, so between the
        // connection above and a new server there is nothing listening — and a
        // launch landing in that gap would find nobody and start a second mixer.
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
    // There is no activation registry on Windows: a second launch reaches the
    // first through the pipe above rather than through anything that would have
    // to be told about it. Which is what `NoBus` means — nothing to tell, and
    // nothing wrong.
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
    ///
    /// The whole contract in one test, against real pipes: `acquire` answers
    /// `Some` for the process that got there first and `None` for the one that
    /// found it — and `None` is what tells a launch it has nothing left to do.
    #[tokio::test]
    async fn the_second_launch_hands_itself_over() {
        // Named for this test so a livemix running on the same machine, or
        // another test, is not what is being detected.
        let id = "livemix-instance-test";

        let first = acquire(id).await;
        assert!(first.is_some(), "the first launch should have claimed it");

        let second = acquire(id).await;
        assert!(
            second.is_none(),
            "the second launch should have handed itself over"
        );

        // And once the first is gone, the pipe is free again: a livemix that was
        // closed must not leave the machine unable to start another.
        drop(first);

        let third = acquire(id).await;
        assert!(
            third.is_some(),
            "a launch after the first one closed should have claimed it"
        );
    }

    /// **Answering one launch must not stop livemix hearing the next.**
    ///
    /// A named pipe instance is spent once a client takes it, so a loop that
    /// answered first and re-listened afterwards would leave a gap where a launch
    /// finds nobody and starts a second mixer. Two activations in a row is what
    /// says the gap is not there.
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

        // Two launches, one after the other. The second is the one that matters:
        // it can only be heard if a listener was put back before the first was
        // answered.
        for launch in 0..2 {
            let mut connected = false;

            // The server re-listens between activations, so a connection may
            // arrive a moment before it is ready.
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
