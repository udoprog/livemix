//! Noticing a recording's file come and go while the desk runs.

use std::collections::HashSet;
use std::convert::Infallible;
use std::time::Duration;

use api::RecordingId;
use tokio::time::{self, MissedTickBehavior};

use crate::shared::Shared;

/// How often every recording's file is looked for.
const INTERVAL: Duration = Duration::from_secs(2);

/// **Look for every recording's file every [`INTERVAL`], for as long as the
/// desk runs**, off the async threads since a slow disk answers slowly.
pub(crate) async fn watch(shared: Shared) -> Infallible {
    let mut interval = time::interval(INTERVAL);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let mut presence = Presence::default();

    loop {
        interval.tick().await;

        let shared = shared.clone();

        match blocking::spawn("track-presence", move || {
            presence.check(&shared);
            presence
        })
        .await
        {
            Ok(checked) => presence = checked,
            Err(error) => {
                tracing::warn!("Could not look for missing recordings: {error}");
                presence = Presence::default();
            }
        }
    }
}

/// **Which recordings' files were missing when last looked at**, so a file
/// deleted or put back while the desk runs is told to every client the same
/// way one missing at startup is: through `RecordingUpdatedEvent::problem`,
/// which the lane's take mark and the library row both read.
///
/// The first pass only learns what is missing: a client that connects is
/// already told that as part of its first sync, so only a change after that
/// is worth a word.
#[derive(Default)]
struct Presence {
    missing: Option<HashSet<RecordingId>>,
}

impl Presence {
    /// Look at every recording's file once, and resync each one whose file
    /// went or came back since the last look. Existence only, never a read.
    fn check(&mut self, shared: &Shared) {
        let state = shared.shared();

        let ids = state
            .recordings()
            .lock()
            .keys()
            .copied()
            .collect::<Vec<_>>();

        let mut missing = HashSet::new();

        for &id in &ids {
            let Some(recording) = state.recording(id) else {
                continue;
            };

            if crate::web::recording_file_problem(&state, &recording)
                == Some(api::ActionRefusal::Missing)
            {
                missing.insert(id);
            }
        }

        if let Some(before) = self.missing.as_ref() {
            for &id in &ids {
                if before.contains(&id) != missing.contains(&id) {
                    state.recheck_recording(id);
                }
            }
        }

        self.missing = Some(missing);
    }
}
