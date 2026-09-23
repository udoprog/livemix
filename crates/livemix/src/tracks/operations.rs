//! File work belongs to the server, independently of the requesting connection.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

#[derive(Default)]
struct State {
    revision: u64,
    restore_ids: HashMap<std::path::PathBuf, api::RecordingId>,
    operations: HashMap<api::RecordingId, api::RecordingOperation>,
}

#[derive(Default)]
pub(crate) struct Operations {
    state: Mutex<State>,
}

impl Operations {
    pub(crate) fn revision(&self) -> u64 {
        self.state.lock().revision
    }

    pub(crate) fn snapshot(&self) -> api::RecordingOperationsEvent {
        let state = self.state.lock();
        let mut operations: Vec<_> = state.operations.values().cloned().collect();
        operations.sort_by_key(|operation| operation.id);
        api::RecordingOperationsEvent {
            revision: state.revision,
            operations,
        }
    }

    #[cfg(test)]
    pub(crate) fn begin(
        self: &Arc<Self>,
        recording_id: api::RecordingId,
        action: api::RecordingHistoryAction,
    ) -> Option<Operation> {
        self.begin_after(recording_id, action, 0)
    }

    pub(crate) fn begin_restore(
        self: &Arc<Self>,
        path: std::path::PathBuf,
        recording_id: Option<api::RecordingId>,
        file: String,
        after: u64,
    ) -> Option<Operation> {
        let id = recording_id.unwrap_or_else(|| {
            *self
                .state
                .lock()
                .restore_ids
                .entry(path)
                .or_insert_with(api::RecordingId::random)
        });
        let operation = self.begin_after(id, api::RecordingHistoryAction::Restored, after)?;
        self.update(id, operation.id, |op| op.file = Some(file));
        Some(operation)
    }

    pub(crate) fn begin_after(
        self: &Arc<Self>,
        recording_id: api::RecordingId,
        action: api::RecordingHistoryAction,
        after: u64,
    ) -> Option<Operation> {
        let mut state = self.state.lock();
        if state
            .operations
            .get(&recording_id)
            .is_some_and(|op| op.outcome.is_none())
        {
            return None;
        }
        state.revision += 1;
        let id = state.revision;
        let started = super::file::now_millis().max(after.saturating_add(1)).max(
            state
                .operations
                .get(&recording_id)
                .map_or(0, |op| op.started.saturating_add(1)),
        );
        state.operations.insert(
            recording_id,
            api::RecordingOperation {
                id,
                file: None,
                recording_id,
                action,
                started,
                progress: None,
                outcome: None,
                detail: None,
            },
        );
        Some(Operation {
            operations: self.clone(),
            recording_id,
            id,
        })
    }

    fn update(
        &self,
        recording_id: api::RecordingId,
        id: u64,
        update: impl FnOnce(&mut api::RecordingOperation),
    ) {
        let mut state = self.state.lock();
        let Some(op) = state.operations.get_mut(&recording_id) else {
            return;
        };
        if op.id != id || op.outcome.is_some() {
            return;
        }
        update(op);
        state.revision += 1;
    }
}

/// A dropped or panicked task must never leave a recording permanently busy.
pub(crate) struct Operation {
    operations: Arc<Operations>,
    recording_id: api::RecordingId,
    id: u64,
}

impl Operation {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn reporter(&self) -> impl FnMut(u64, u64) + Send + 'static {
        let operations = self.operations.clone();
        let recording_id = self.recording_id;
        let id = self.id;
        move |frames, total_frames| {
            operations.update(recording_id, id, |op| {
                op.progress = Some(api::RecordingOperationProgress {
                    frames,
                    total_frames,
                });
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn finish(self, outcome: api::RecordingHistoryOutcome) {
        self.finish_with_detail(outcome, None);
    }

    pub(crate) fn finish_with_detail(
        self,
        outcome: api::RecordingHistoryOutcome,
        detail: Option<api::RecordingHistoryDetail>,
    ) {
        self.operations.update(self.recording_id, self.id, |op| {
            op.outcome = Some(outcome);
            op.detail = detail;
        });
    }

    pub(crate) fn entry(&self) -> api::RecordingOperation {
        self.operations.state.lock().operations[&self.recording_id].clone()
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        self.operations.update(self.recording_id, self.id, |op| {
            op.outcome = Some(api::RecordingHistoryOutcome::Failed);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_stem_restore_requests_share_admission_by_full_path() {
        let operations = Arc::new(Operations::default());
        let path = std::path::PathBuf::from("/takes/plain.wav");
        let first = operations
            .begin_restore(path.clone(), None, "plain.wav".into(), 0)
            .unwrap();
        assert!(
            operations
                .begin_restore(path.clone(), None, "plain.wav".into(), 0)
                .is_none()
        );
        let other = operations
            .begin_restore("/other/plain.wav".into(), None, "plain.wav".into(), 0)
            .unwrap();
        assert_ne!(first.entry().recording_id, other.entry().recording_id);
        assert_ne!(first.id(), other.id());
        assert_eq!(first.entry().file.as_deref(), Some("plain.wav"));
        let id = first.entry().recording_id;
        first.finish(api::RecordingHistoryOutcome::Failed);
        let retry = operations
            .begin_restore(path, None, "plain.wav".into(), 0)
            .unwrap();
        assert_eq!(retry.entry().recording_id, id);
    }

    #[test]
    fn operation_start_times_follow_durable_history_even_if_the_clock_moves_back() {
        let operations = Arc::new(Operations::default());
        let recording = api::RecordingId::random();
        let after = super::super::file::now_millis() + 60_000;
        let first = operations
            .begin_after(recording, api::RecordingHistoryAction::Checked, after)
            .expect("admitted");
        assert_eq!(first.entry().started, after + 1);
        first.finish(api::RecordingHistoryOutcome::Succeeded);
        let second = operations
            .begin_after(recording, api::RecordingHistoryAction::Repaired, 0)
            .expect("admitted");
        assert_eq!(second.entry().started, after + 2);
    }

    #[test]
    fn concurrent_requests_share_one_job_and_snapshots_include_progress() {
        let operations = Arc::new(Operations::default());
        let recording = api::RecordingId::random();
        let operation = operations
            .begin(recording, api::RecordingHistoryAction::Rebuilt)
            .expect("admitted");
        assert!(
            operations
                .begin(recording, api::RecordingHistoryAction::Rebuilt)
                .is_none()
        );
        operation.reporter()(50, 100);
        let snapshot = operations.snapshot();
        assert_eq!(snapshot.operations.len(), 1);
        assert_eq!(
            snapshot.operations[0].progress,
            Some(api::RecordingOperationProgress {
                frames: 50,
                total_frames: 100
            })
        );
        assert!(snapshot.operations[0].outcome.is_none());
        operation.finish(api::RecordingHistoryOutcome::Succeeded);
        let finished = operations.snapshot();
        assert!(finished.revision > snapshot.revision);
        assert_eq!(
            finished.operations[0].outcome,
            Some(api::RecordingHistoryOutcome::Succeeded)
        );
    }

    #[test]
    fn a_late_report_cannot_change_a_finished_or_replacement_job() {
        let operations = Arc::new(Operations::default());
        let recording = api::RecordingId::random();
        let first = operations
            .begin(recording, api::RecordingHistoryAction::Rebuilt)
            .expect("admitted");
        let mut late = first.reporter();
        first.finish(api::RecordingHistoryOutcome::Failed);
        let finished = operations.snapshot();
        late(100, 100);
        assert_eq!(operations.snapshot(), finished);
        let second = operations
            .begin(recording, api::RecordingHistoryAction::Rebuilt)
            .expect("retry");
        let replacement = operations.snapshot();
        late(100, 100);
        assert_eq!(operations.snapshot(), replacement);
        assert_ne!(finished.operations[0].id, replacement.operations[0].id);
        second.finish(api::RecordingHistoryOutcome::Succeeded);
    }

    #[test]
    fn dropping_a_job_settles_failure_and_allows_retry() {
        let operations = Arc::new(Operations::default());
        let recording = api::RecordingId::random();
        let operation = operations
            .begin(recording, api::RecordingHistoryAction::Rebuilt)
            .expect("admitted");
        drop(operation);
        assert_eq!(
            operations.snapshot().operations[0].outcome,
            Some(api::RecordingHistoryOutcome::Failed)
        );
        assert!(
            operations
                .begin(recording, api::RecordingHistoryAction::Rebuilt)
                .is_some()
        );
    }
}
