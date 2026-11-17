//! **Giving the recordings of a desk from before owners a project**, once, at
//! startup. See [`SharedState::assign_recording_owners`].

use crate::shared::{Shared, SharedState};

/// The one-off job's name in the `done` table.
const DONE: &str = "recording-owners";

/// Run the assignment unless this desk already has.
pub(crate) async fn at_startup(shared: &Shared) {
    let state = shared.shared();
    let db = state.db();

    if let Some(db) = &db {
        match db.is_done(DONE).await {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(
                    ?error,
                    "Could not tell whether recordings were given projects"
                );
                return;
            }
        }
    }

    run(&state);

    if let Some(db) = db
        && let Err(error) = db.set_done(DONE).await
    {
        tracing::warn!(
            ?error,
            "Could not write down that recordings were given projects"
        );
    }
}

pub(crate) fn run(state: &SharedState<'_>) {
    let assigned = state.assign_recording_owners(super::file::now_millis());

    if assigned.owned > 0 || assigned.folders > 0 {
        tracing::info!(
            recordings = assigned.owned,
            copies = assigned.copies,
            projects = assigned.projects,
            unsorted = assigned.unsorted,
            folders = assigned.folders,
            "Gave every recording a project: one copy per further project that plays it, the rest to Unsorted"
        );
    }
}

#[cfg(test)]
mod tests;
