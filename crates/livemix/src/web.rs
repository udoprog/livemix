use std::fmt;
use std::io::Read;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as PollContext, Poll};

use anyhow::Result;
use axum::Router;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use bytes::Bytes;
use futures_core::Stream;
use musli_web::api::ChannelId;
use musli_web::axum08;
use musli_web::ws;
use tokio::net::TcpListener;
use tokio::time::{self, Duration};
use tracing::Instrument;

use crate::shared::{self, ClientEvent};
use crate::storage::Storage;
use crate::{Shared, SharedClient, SpectraFrame};

mod http_api;
mod moving;
mod origin;

#[cfg(test)]
mod automatic_peaks_tests;
#[cfg(test)]
mod import_tests;

/// When a project is being saved, in epoch milliseconds -- zero where the clock
/// cannot be read, which the library draws as unknown rather than as 1970.
fn project_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0)
}

fn history_outcome(refusal: Option<api::ActionRefusal>) -> api::RecordingHistoryOutcome {
    match refusal {
        None => api::RecordingHistoryOutcome::Succeeded,
        Some(api::ActionRefusal::Failed) => api::RecordingHistoryOutcome::Failed,
        Some(reason) => api::RecordingHistoryOutcome::Refused(reason),
    }
}

fn begin_recording_operation(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    id: api::RecordingId,
    action: api::RecordingHistoryAction,
) -> Option<crate::tracks::operations::Operation> {
    let after = shared
        .recordings()
        .lock()
        .get(&id)
        .and_then(|recording| recording.history.first())
        .map_or(0, |entry| entry.at);
    cache.operations.begin_after(id, action, after)
}

fn finish_recording_operation(
    shared: &shared::SharedState<'_>,
    operation: crate::tracks::operations::Operation,
    outcome: api::RecordingHistoryOutcome,
    detail: Option<api::RecordingHistoryDetail>,
) {
    let entry = operation.entry();
    shared.add_recording_history_at(
        entry.recording_id,
        entry.started,
        entry.action,
        outcome.clone(),
        detail.clone(),
    );
    operation.finish_with_detail(outcome, detail);
}

async fn check_with_history(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    id: api::RecordingId,
) -> api::CheckRecordingResponse {
    let Some(operation) =
        begin_recording_operation(shared, cache, id, api::RecordingHistoryAction::Checked)
    else {
        return api::CheckRecordingResponse {
            refusal: Some(api::ActionRefusal::Busy),
            ..Default::default()
        };
    };
    let mut response = check_recording(shared, id).await;
    response.operation_id = Some(operation.id());
    finish_recording_operation(
        shared,
        operation,
        history_outcome(response.refusal),
        Some(api::RecordingHistoryDetail::Check {
            issues: response.issues.clone(),
        }),
    );
    response
}

async fn repair_with_history(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    id: api::RecordingId,
    accept_loss: Option<u64>,
) -> api::RepairRecordingResponse {
    let Some(operation) =
        begin_recording_operation(shared, cache, id, api::RecordingHistoryAction::Repaired)
    else {
        return api::RepairRecordingResponse {
            operation_id: None,
            file: api::FileOutcome::Refused(api::ActionRefusal::Busy),
            waveform: api::WaveformOutcome::Refused(api::ActionRefusal::Busy),
            accepted_loss_bytes: None,
        };
    };
    let mut response =
        repair_recording_with_progress(shared, cache, id, accept_loss, operation.reporter()).await;
    response.operation_id = Some(operation.id());
    let refusal = match (&response.file, &response.waveform) {
        (api::FileOutcome::Refused(reason), _) | (_, api::WaveformOutcome::Refused(reason)) => {
            Some(*reason)
        }
        _ => None,
    };
    finish_recording_operation(
        shared,
        operation,
        history_outcome(refusal),
        Some(api::RecordingHistoryDetail::Repair {
            file: response.file,
            waveform: response.waveform,
            accepted_loss_bytes: response.accepted_loss_bytes,
        }),
    );
    response
}

async fn convert_with_history(
    server: &Shared,
    origin: ChannelId,
    cache: &crate::tracks::peaks::Cache,
    id: api::RecordingId,
    format: api::RecordingFormat,
) -> api::ConvertRecordingResponse {
    let shared = server.shared_from(origin);
    let Some(operation) =
        begin_recording_operation(&shared, cache, id, api::RecordingHistoryAction::Converted)
    else {
        return api::ConvertRecordingResponse {
            converted: false,
            refusal: Some(api::ActionRefusal::Busy),
            too_loud: false,
        };
    };
    let (response, detail) =
        convert_recording(server, &shared, id, format, operation.reporter()).await;
    finish_recording_operation(
        &shared,
        operation,
        history_outcome(response.refusal),
        detail,
    );
    response
}

/// **Convert a WAV recording to `format`**, its WAV going to Trash; see
/// [`crate::tracks::compress::convert`].
async fn convert_recording(
    server: &Shared,
    shared: &shared::SharedState<'_>,
    recording_id: api::RecordingId,
    format: api::RecordingFormat,
    progress: impl FnMut(u64, u64) + Send + 'static,
) -> (
    api::ConvertRecordingResponse,
    Option<api::RecordingHistoryDetail>,
) {
    fn refused(
        reason: api::ActionRefusal,
    ) -> (
        api::ConvertRecordingResponse,
        Option<api::RecordingHistoryDetail>,
    ) {
        (
            api::ConvertRecordingResponse {
                converted: false,
                refusal: Some(reason),
                too_loud: false,
            },
            None,
        )
    }

    if recording_is_live(shared, recording_id) {
        return refused(api::ActionRefusal::Recording);
    }

    let Some(recording) = shared.recording(recording_id) else {
        return refused(api::ActionRefusal::Missing);
    };

    if recording.removed {
        return refused(api::ActionRefusal::Removed);
    }

    if recording.file.is_empty() {
        return refused(api::ActionRefusal::Missing);
    }

    let files = shared.track_files();
    let path = files.directory().join(&recording.file);
    let storage = files.storage.clone();
    let present = blocking::spawn("library-recording-present", move || storage.exists(&path))
        .await
        .unwrap_or(false);

    if !present {
        return refused(api::ActionRefusal::Missing);
    }

    match crate::tracks::compress::convert(server, recording_id, format, progress).await {
        Ok(crate::tracks::compress::Compressed::Converted) => (
            api::ConvertRecordingResponse {
                converted: true,
                refusal: None,
                too_loud: false,
            },
            None,
        ),
        Ok(crate::tracks::compress::Compressed::Skipped) => refused(api::ActionRefusal::Failed),
        Err(error) if crate::tracks::flac::is_too_loud(&error) => (
            api::ConvertRecordingResponse {
                converted: false,
                refusal: Some(api::ActionRefusal::Failed),
                too_loud: true,
            },
            Some(api::RecordingHistoryDetail::TooLoud),
        ),
        Err(error) => {
            tracing::warn!(?error, ?recording_id, ?format, "Converting a recording");
            refused(api::ActionRefusal::Failed)
        }
    }
}

async fn remove_with_history(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    id: api::RecordingId,
) -> api::RemoveRecordingResponse {
    let Some(operation) =
        begin_recording_operation(shared, cache, id, api::RecordingHistoryAction::Retired)
    else {
        return api::RemoveRecordingResponse {
            removed: false,
            refusal: Some(api::ActionRefusal::Busy),
        };
    };
    let response = remove_recording(shared, id).await;
    finish_recording_operation(shared, operation, history_outcome(response.refusal), None);
    response
}

/// **The Trash the desk shows**: the open project's removed recordings, or
/// with none open the unowned ones and the audio no recording names.
async fn open_trash(shared: &shared::SharedState<'_>) -> Result<Vec<api::RetiredTake>> {
    let files = shared.track_files();
    let directory = files.directory().to_owned();
    let storage = files.storage.clone();
    let known = crate::tracks::retired::known(shared.db().as_ref()).await;
    let removed = crate::tracks::retired::removed_rows(shared);

    let mut takes = blocking::spawn("retired-takes", move || {
        crate::tracks::retired::trash(&*storage, &directory, &known, &removed)
    })
    .await??;

    let open = shared.open_project_id();
    let recordings = shared.recordings().lock();

    takes.retain(|take| match take.recording_id {
        Some(id) => recordings.get(&id).is_some_and(|r| r.project == open),
        None => open.is_none(),
    });

    Ok(takes)
}

/// **Delete one Trash entry for good.** An entry that is a recording is
/// deleted the way [`delete_recording`] deletes one, so its file stays while
/// another recording names it. Audio no recording names, and a recording
/// whose audio was already gone with nothing else on its file, is removed by
/// file.
async fn remove_trash_entry(
    shared: &shared::SharedState<'_>,
    file: String,
    recording_id: Option<api::RecordingId>,
) -> Option<api::ActionRefusal> {
    let by_file = match recording_id {
        None => Some(file),
        Some(id) => {
            let Some(recording) = shared.recording(id).filter(|r| {
                r.removed && (r.file == file || crate::tracks::tree::file_name_of(&r.file) == file)
            }) else {
                return Some(api::ActionRefusal::Missing);
            };

            let files = shared.track_files();
            let there = crate::tracks::tree::resolve(files.directory(), &recording.file)
                .is_some_and(|path| files.storage().exists(&path));

            (!there && !shared.file_named_elsewhere(id, &recording.file)).then_some(file)
        }
    };

    let Some(file) = by_file else {
        return delete_recording(shared, recording_id?).await;
    };

    crate::tracks::retired::remove_for_good(shared, Some(file))
        .await
        .err()
        .map(|error| {
            tracing::warn!(?error, "Removing retired take");
            api::ActionRefusal::Failed
        })
}

/// **Empty the Trash the desk shows**, entry by entry; see [`open_trash`].
async fn empty_trash(shared: &shared::SharedState<'_>) -> Option<api::ActionRefusal> {
    let takes = match open_trash(shared).await {
        Ok(takes) => takes,
        Err(error) => {
            tracing::warn!(?error, "Listing Trash to empty it");
            return Some(api::ActionRefusal::Failed);
        }
    };

    let mut refusal = None;

    for take in takes {
        if let Some(refused) = remove_trash_entry(shared, take.file, take.recording_id).await {
            refusal.get_or_insert(refused);
        }
    }

    refusal
}

/// **Delete a recording's file from the disk for good**, from the Library or
/// from among the removed: it is removed where it is first if it was not
/// already, then deleted the way a removed one is, so its row goes unless
/// something still names it. A recording whose file is already gone, or
/// whose file another recording also names, has only its row to forget.
async fn delete_recording(
    shared: &shared::SharedState<'_>,
    recording_id: api::RecordingId,
) -> Option<api::ActionRefusal> {
    let _working = shared.library_work().lock().await;
    delete_recording_locked(shared, recording_id).await
}

/// [`delete_recording`] for a caller already holding the Library's work.
async fn delete_recording_locked(
    shared: &shared::SharedState<'_>,
    recording_id: api::RecordingId,
) -> Option<api::ActionRefusal> {
    let Some(recording) = shared.recording(recording_id) else {
        return Some(api::ActionRefusal::Missing);
    };

    if recording_is_live(shared, recording_id) {
        return Some(api::ActionRefusal::Recording);
    }

    if !recording.removed {
        let removed = remove_recording(shared, recording_id).await;

        if let Some(refusal) = removed.refusal {
            return Some(refusal);
        }
    }

    let files = shared.track_files();
    let there = crate::tracks::tree::resolve(files.directory(), &recording.file)
        .is_some_and(|path| files.storage().exists(&path));

    if !there || shared.file_named_elsewhere(recording_id, &recording.file) {
        if let Err(error) = files.remove_peaks(recording_id) {
            tracing::warn!(?error, "Deleting a waveform summary");
            return Some(api::ActionRefusal::Failed);
        }
        shared.forget_recordings(|r| r.id == recording_id);
        return None;
    }

    match crate::tracks::retired::remove_for_good_locked(shared, Some(recording.file)).await {
        Ok(_) => None,
        Err(error) => {
            tracing::warn!(?error, "Deleting a removed recording");
            Some(api::ActionRefusal::Failed)
        }
    }
}

/// **Remove a folder of the open project's Library with all it holds**, as
/// one request: every recording filed under it goes as `contents` says, and
/// then the folder and every folder inside it. Nothing is changed while any
/// of those recordings is being recorded. A recording that cannot go stops
/// there, keeping the folders that still hold something.
async fn remove_library_folder(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    folder: &str,
    contents: api::FolderContents,
) -> Option<api::LibraryRefusal> {
    use crate::tracks::library_files;

    let _working = shared.library_work().lock().await;
    let owner = shared.open_project_id();

    let recordings = match library_files::folder_recordings(shared, owner, folder) {
        Ok(recordings) => recordings,
        Err(refusal) => return Some(refusal),
    };

    if recordings.iter().any(|&id| recording_is_live(shared, id)) {
        return Some(api::LibraryRefusal::Busy);
    }

    for id in recordings {
        let refusal = match contents {
            api::FolderContents::Trash => remove_with_history(shared, cache, id).await.refusal,
            api::FolderContents::Delete => delete_recording_locked(shared, id).await,
        };

        if let Some(refusal) = refusal {
            tracing::warn!(?refusal, ?id, ?contents, "Removing a Library folder");

            return Some(match refusal {
                api::ActionRefusal::Recording | api::ActionRefusal::Busy => {
                    api::LibraryRefusal::Busy
                }
                api::ActionRefusal::Missing => api::LibraryRefusal::Missing,
                _ => api::LibraryRefusal::Failed,
            });
        }
    }

    library_files::remove_folder(shared, owner, folder).err()
}

#[cfg(test)]
async fn restore_with_history(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    file: String,
) -> api::RetiredTakeResponse {
    restore_with_history_of(shared, cache, file, None).await
}

/// Restore a Trash entry, `pick` being the entry's recording where it is one.
async fn restore_with_history_of(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    file: String,
    pick: Option<api::RecordingId>,
) -> api::RetiredTakeResponse {
    let old_id = pick
        .or_else(|| retired_recording(shared, &file))
        .or_else(|| crate::tracks::file::stem_recording_id(retired_file_stem(&file)));
    let after = old_id
        .and_then(|id| shared.recording(id))
        .and_then(|row| row.history.first().map(|entry| entry.at))
        .unwrap_or(0);
    let Some(operation) = cache.operations.begin_restore(
        shared.track_files().directory().join(&file),
        old_id,
        file.clone(),
        after,
    ) else {
        return api::RetiredTakeResponse {
            refusal: Some(api::ActionRefusal::Busy),
        };
    };
    let started = operation.entry().started;
    let (restored_id, refusal) = if shared.track_files().is_unset() {
        (old_id, Some(api::ActionRefusal::Missing))
    } else {
        restored_history_target(
            restore_retired_take_of(shared, file, pick).await,
            old_id,
            |error| {
                tracing::warn!(?error, "Restoring retired take");
                api::ActionRefusal::Failed
            },
        )
    };
    finish_recording_operation(shared, operation, history_outcome(refusal), None);
    if let Some(id) = restored_id.filter(|id| Some(*id) != old_id) {
        shared.add_recording_history_at(
            id,
            started,
            api::RecordingHistoryAction::Restored,
            history_outcome(refusal),
            None,
        );
    }
    api::RetiredTakeResponse { refusal }
}

fn take_player_error(error: &anyhow::Error) -> api::TakePlayerError {
    match error.to_string().as_str() {
        "Player load was superseded" => api::TakePlayerError::Busy,
        "Bus has no audio channels" | "Port has no audio channels" => api::TakePlayerError::NoAudio,
        "No take is loaded" | "No such bus" | "No such port" => api::TakePlayerError::Missing,
        "WAV header is unavailable" | "FLAC header is unavailable" => {
            api::TakePlayerError::Unreadable
        }
        "unsupported player channel count" => api::TakePlayerError::UnsupportedChannels,
        "completed WAV has no final length" => api::TakePlayerError::Unreadable,
        "take is too long to load into memory" => api::TakePlayerError::TooLong,
        _ => api::TakePlayerError::Failed,
    }
}

fn autostart_refusal(kind: autostart::SetFailure) -> api::AutostartRefusal {
    match kind {
        autostart::SetFailure::ResolvingExecutable => api::AutostartRefusal::ResolvingExecutable,
        autostart::SetFailure::CreatingDirectory => api::AutostartRefusal::CreatingDirectory,
        autostart::SetFailure::WritingEntry => api::AutostartRefusal::WritingEntry,
        autostart::SetFailure::RemovingEntry => api::AutostartRefusal::RemovingEntry,
        autostart::SetFailure::Failed => api::AutostartRefusal::Failed,
    }
}

fn launch_restart_with(
    exe: impl AsRef<std::path::Path>,
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> anyhow::Result<std::process::ChildStdin> {
    let mut child = std::process::Command::new(exe.as_ref())
        .args(args)
        .env("LIVEMIX_RESTART_WAIT", "1")
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("restart child stdin was not piped"))
}

fn launch_restart() -> anyhow::Result<std::process::ChildStdin> {
    launch_restart_with(std::env::current_exe()?, std::env::args_os().skip(1))
}

#[cfg(test)]
mod concurrent_take_tests;

#[cfg(test)]
mod convert_tests;

#[cfg(test)]
mod delete_tests;

#[cfg(test)]
mod folder_tests;

#[cfg(test)]
mod restore_tests;

#[cfg(test)]
mod shared_file_tests;

async fn load_take_player(
    shared: &shared::SharedState<'_>,
    request: &api::LoadTakePlayerRequest,
) -> Result<()> {
    let revision = shared.begin_take_player_load(request.target)?;
    let files = shared.track_files();
    let path = files.directory.join(&request.path);
    // Capture authoritative writer state before opening the independent reader.
    let active: Vec<_> = shared
        .tracks()
        .lock()
        .values()
        .flat_map(|track| track.snippets.values())
        .filter(|snippet| snippet.recording)
        .flat_map(|snippet| snippet.parts.iter().map(|part| part.recording_id))
        .collect();
    let recording = {
        let recordings = shared.recordings().lock();
        active
            .iter()
            .filter_map(|id| recordings.get(id))
            .find(|recording| files.directory.join(&recording.file) == path)
            .map(|recording| {
                (
                    recording.id,
                    recording.rate,
                    recording.channels,
                    recording.frames,
                )
            })
    };
    // A never-written choice resolves to the take player's own default rather
    // than being trusted verbatim from the wire.
    let insertion = request.insertion.take_player();
    let player = blocking::spawn("take-player-load", move || {
        if let Some((id, rate, channels, frames)) = recording {
            return crate::tracks::player::Buffered::load(
                files, path, id, rate, channels, frames, insertion,
            );
        }
        crate::tracks::player::Buffered::completed(files, path, insertion)
    })
    .await??;
    shared.attach_take_player(request.target, revision, player)
}

/// What a websocket is served from: the mixer's own state, and the things
/// alongside it which are not part of the model everyone is sharing.
#[derive(Clone)]
pub(crate) struct WebState {
    shared: Shared,
    autostart: Option<Arc<autostart::Autostart>>,
    bound: Arc<Bound>,
    stopping: crate::application::Stopping,
    peaks: Arc<crate::tracks::peaks::Cache>,
    closed: tokio::sync::watch::Receiver<bool>,
    engine: Arc<crate::network::Engine>,
    taking: crate::network::Offer,
    deferrable_channels: crate::application::DeferrableChannels,
    protocol_version: Option<u32>,
    protocol_probe: bool,
}

/// What a peer socket is served from. The mixer's state and the one signal that
/// says this server is stopping, and deliberately nothing else this state holds:
/// there is nothing else on it a peer has any business reaching.
#[derive(Clone)]
pub(crate) struct PeerState {
    pub(crate) shared: Shared,
    pub(crate) engine: Arc<crate::network::Engine>,
    pub(crate) taking: crate::network::Offer,
    pub(crate) closed: tokio::sync::watch::Receiver<bool>,
}

pub(crate) fn common_routes(router: Router, state: WebState) -> Router {
    router
        .route("/ws", any(handler).with_state(state.clone()))
        .route(
            "/peer",
            any(crate::peer::handler).with_state(PeerState {
                shared: state.shared.clone(),
                engine: state.engine.clone(),
                taking: state.taking.clone(),
                closed: state.closed.clone(),
            }),
        )
        .route(
            "/tracks/export",
            axum::routing::get(export).with_state(state.clone()),
        )
        .route(
            "/tracks/import",
            axum::routing::post(import).with_state(state.clone()),
        )
        .route("/api/{*rest}", any(http_api::handler).with_state(state))
}

/// What an import was aimed at: a lane and a place on the timeline. Neither
/// is named for an import straight into the library, which brings the file in
/// as a recording nothing plays yet.
struct Import {
    track: Option<api::TrackId>,
    at: u64,
    /// The uploaded file's own name, which the recording is named after.
    name: Option<String>,
    /// The Library folder a library-only import is filed in.
    folder: String,
}

impl Import {
    fn parse(query: Option<&str>) -> Self {
        let mut import = Import {
            track: None,
            at: 0,
            name: None,
            folder: String::new(),
        };

        for pair in query.unwrap_or_default().split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };

            match key {
                "track" => import.track = value.parse::<api::TrackId>().ok(),
                "at" => import.at = value.parse::<u64>().unwrap_or(0),
                "name" => import.name = percent_decoded(value),
                "folder" => import.folder = percent_decoded(value).unwrap_or_default(),
                _ => {}
            }
        }

        import
    }
}

/// A query value as `encodeURIComponent` wrote it, or `None` where it is not
/// one.
fn percent_decoded(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();

    while let [first, tail @ ..] = rest {
        match (first, tail) {
            (b'%', [high, low, tail @ ..]) => {
                let hex = std::str::from_utf8(&[*high, *low]).ok()?.to_owned();
                bytes.push(u8::from_str_radix(&hex, 16).ok()?);
                rest = tail;
            }
            (b'%', _) => return None,
            (byte, tail) => {
                bytes.push(*byte);
                rest = tail;
            }
        }
    }

    String::from_utf8(bytes).ok()
}

/// Take a WAV, or a MIDI take, either onto a lane as a finished take or
/// straight into the library, named after the uploaded file where the query
/// gives its name. A library-only import (no `track` named) is filed in the
/// query's `folder` and hands the new recording's id back as the response
/// body, in plain text, so the caller can follow it -- there is no other way
/// for it to learn the id, since nothing about this request rides the
/// websocket the rest of the library's edits use.
async fn import(
    State(state): State<WebState>,
    uri: axum::http::Uri,
    body: axum::body::Body,
) -> Response {
    receive_import(state.shared, Import::parse(uri.query()), body, IMPORT_LIMIT).await
}

const IMPORT_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

/// Only an explicit end marker completes an upload; channel closure is cancellation.
struct Upload {
    chunks: tokio::sync::mpsc::Receiver<Option<Bytes>>,
    current: std::io::Cursor<Bytes>,
    finished: bool,
}

impl Read for Upload {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            let n = self.current.read(out)?;
            if n != 0 || self.finished {
                return Ok(n);
            }
            match self.chunks.blocking_recv() {
                Some(Some(bytes)) => self.current = std::io::Cursor::new(bytes),
                Some(None) => self.finished = true,
                None => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "Upload disconnected",
                    ));
                }
            }
        }
    }
}

async fn receive_import(
    shared: Shared,
    import: Import,
    body: axum::body::Body,
    limit: u64,
) -> Response {
    use axum::http::StatusCode;

    let files = shared.shared().track_files();
    if files.is_unset() {
        return StatusCode::CONFLICT.into_response();
    }
    if import
        .track
        .is_some_and(|id| !shared.shared().tracks().lock().contains_key(&id))
    {
        return StatusCode::NOT_FOUND.into_response();
    }

    let (send, chunks) = tokio::sync::mpsc::channel(2);
    let mut written = blocking::spawn("track-import", move || -> Result<Response> {
        let recording_id = api::RecordingId::random();
        let started = crate::tracks::file::now_millis();
        let pending = crate::tracks::import::prepare(
            &files,
            recording_id,
            Upload {
                chunks,
                current: std::io::Cursor::new(Bytes::new()),
                finished: false,
            },
        )?;
        let state = shared.shared();
        let name = import
            .name
            .as_deref()
            .and_then(crate::tracks::library_files::upload_name);
        let response = if let Some(track_id) = import.track {
            if state
                .import_recording(
                    recording_id,
                    track_id,
                    import.at,
                    &pending.imported,
                    started,
                )
                .is_none()
            {
                return Ok(StatusCode::NOT_FOUND.into_response());
            }
            crate::tracks::library_files::file_import(&state, recording_id, "", name);
            StatusCode::NO_CONTENT.into_response()
        } else {
            state.add_library_recording(recording_id, &pending.imported, started);
            crate::tracks::library_files::file_import(&state, recording_id, &import.folder, name);
            (StatusCode::OK, recording_id.to_string()).into_response()
        };
        pending.commit();
        Ok(response)
    });

    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    let mut refusal = None;
    loop {
        let chunk = tokio::select! {
            result = &mut written => return import_response(result),
            chunk = std::future::poll_fn(|cx| Pin::new(&mut stream).poll_next(cx)) => chunk,
        };
        let Some(chunk) = chunk else { break };
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(_) => {
                refusal = Some(StatusCode::BAD_REQUEST);
                break;
            }
        };
        size = size.saturating_add(chunk.len() as u64);
        if size > limit {
            refusal = Some(StatusCode::PAYLOAD_TOO_LARGE);
            break;
        }
        if send.send(Some(chunk)).await.is_err() {
            break;
        }
    }
    if refusal.is_none() {
        _ = send.send(None).await;
    }
    drop(send);
    let result = written.await;
    if let Some(status) = refusal {
        return status.into_response();
    }
    import_response(result)
}

fn import_response(
    result: std::result::Result<Result<Response>, tokio::task::JoinError>,
) -> Response {
    use axum::http::StatusCode;
    match result {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            tracing::warn!(?error, "Could not import a take");
            StatusCode::BAD_REQUEST.into_response()
        }
        Err(error) => {
            tracing::error!(?error, "Could not import a take");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// What an export was asked for: whole lanes, individual takes, or both.
#[derive(Default)]
struct Export {
    tracks: Vec<api::TrackId>,
    snippets: Vec<api::SnippetId>,
}

impl Export {
    /// Read the two lists out of a raw query string.
    fn parse(query: Option<&str>) -> Self {
        let mut export = Export::default();

        for pair in query.unwrap_or_default().split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };

            match key {
                "track" => export.tracks.extend(value.parse::<api::TrackId>().ok()),
                "snippet" => export.snippets.extend(value.parse::<api::SnippetId>().ok()),
                _ => {}
            }
        }

        export
    }

    fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.snippets.is_empty()
    }
}

/// Render the selected tracks and hand them back.
async fn export(State(state): State<WebState>, uri: axum::http::Uri) -> Response {
    use axum::http::{StatusCode, header};

    let query = Export::parse(uri.query());

    if query.is_empty() {
        return (StatusCode::BAD_REQUEST, "nothing named").into_response();
    }

    let shared = state.shared.clone();

    // A selection naming exactly one thing is what a "long export" means in
    // practice -- one whole lane, or one long take -- and is the shape that
    // used to render entirely into one `Vec<u8>` before anything was sent: a
    // three-hour stereo take is a single ~4.4 GiB allocation on a machine
    // that is also running a live audio desk (5e7edfd8). Render it straight
    // to a file and stream the response from there instead. A selection of
    // several used to bundle through `gather`/`zip` in memory the same way;
    // it now renders every item to its own scratch file too and streams a
    // hand-built zip back from those, for the same reason (d97bac75) -- each
    // member of a bundle is one lane or take a person chose deliberately, not
    // the accidental multi-hour case this guards against, but a bundle can
    // still be large and nothing here may assume storage is a filesystem.
    if query.tracks.len() + query.snippets.len() == 1 {
        return export_one(
            shared,
            query.tracks.first().copied(),
            query.snippets.first().copied(),
        )
        .await;
    }

    let (mut rendered, refused, storage) = match blocking::spawn("track-export", move || {
        let state = shared.shared();
        let files = state.track_files();
        let storage = files.storage.clone();
        let directory = files.directory().to_path_buf();

        let (rendered, refused) = gather_to_files(
            &shared,
            &*storage,
            &directory,
            &query.tracks,
            &query.snippets,
        );

        (rendered, refused, storage)
    })
    .await
    {
        Ok(triple) => triple,
        Err(error) => {
            tracing::error!("Export failed: {error}");
            return (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response();
        }
    };

    if rendered.is_empty() {
        return match Refused::answer(&refused) {
            Some(said) => (StatusCode::BAD_REQUEST, said).into_response(),
            None if refused.is_empty() => {
                (StatusCode::NO_CONTENT, "nothing recorded").into_response()
            }
            None => (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response(),
        };
    }

    if rendered.len() == 1 {
        let Some(file) = rendered.pop() else {
            return (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response();
        };

        let body = axum::body::Body::from_stream(export_stream(storage, file.path));

        return (
            [
                (header::CONTENT_TYPE, String::from("audio/wav")),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{}\"", file.name),
                ),
            ],
            body,
        )
            .into_response();
    }

    let body = axum::body::Body::from_stream(export_zip_stream(storage, rendered));

    (
        [
            (header::CONTENT_TYPE, String::from("application/zip")),
            (
                header::CONTENT_DISPOSITION,
                String::from("attachment; filename=\"tracks.zip\""),
            ),
        ],
        body,
    )
        .into_response()
}

/// Render the single track or take named by `track_id`/`snippet_id` to a
/// scratch file, then stream that file back as the response body through
/// [`Storage`] -- the same abstraction the render itself wrote through, never
/// around it -- so its whole audio is never resident in memory at once, on
/// either side of the render, and this works the same whether storage is a
/// real filesystem or, in a test, in memory with no filesystem at all. The
/// caller has already checked that exactly one of the two is `Some`.
async fn export_one(
    shared: Shared,
    track_id: Option<api::TrackId>,
    snippet_id: Option<api::SnippetId>,
) -> Response {
    use axum::http::{StatusCode, header};

    let outcome = blocking::spawn("track-export", move || {
        let state = shared.shared();
        let files = state.track_files();
        let storage = files.storage.clone();
        let path = files
            .directory()
            .join(crate::tracks::export::temp_export_name());

        let rendered = if let Some(track_id) = track_id {
            crate::tracks::export::render_to_file(&shared, track_id, &*storage, &path)
        } else if let Some(snippet_id) = snippet_id {
            crate::tracks::export::take_to_file(&shared, snippet_id, &*storage, &path)
        } else {
            return Ok(None);
        };

        match rendered {
            Ok(Some(name)) => Ok(Some((name, path, storage))),
            Ok(None) => Ok(None),
            Err(error) => Err(match (track_id, snippet_id) {
                (Some(track_id), _) => Refused::of(track_id, &error),
                (_, Some(snippet_id)) => Refused::of(snippet_id, &error),
                (None, None) => Refused::Hidden,
            }),
        }
    })
    .await;

    let (name, path, storage) = match outcome {
        Ok(Ok(Some(triple))) => triple,
        Ok(Ok(None)) => return (StatusCode::NO_CONTENT, "nothing recorded").into_response(),
        Ok(Err(Refused::Told(said))) => return (StatusCode::BAD_REQUEST, said).into_response(),
        Ok(Err(Refused::Hidden)) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response();
        }
        Err(error) => {
            tracing::error!("Export failed: {error}");
            return (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response();
        }
    };

    let body = axum::body::Body::from_stream(export_stream(storage, path));

    (
        [
            (header::CONTENT_TYPE, String::from("audio/wav")),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        body,
    )
        .into_response()
}

/// Read a rendered export back a block at a time on a blocking task, through
/// `storage` rather than any assumption that it is a real filesystem, and hand
/// the blocks to the async response body over a channel. The scratch file at
/// `path` is removed, also through `storage`, once nothing will read it again
/// -- whichever of the three ways that happens: the read finishes, the read
/// fails, or the client hangs up and drops the receiving end, which the
/// blocking task discovers the next time it tries to send a block.
fn export_stream(
    storage: Arc<dyn Storage>,
    path: PathBuf,
) -> impl Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    let (sender, receiver) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);

    blocking::spawn("track-export-stream", move || {
        let outcome = (|| -> std::io::Result<()> {
            let mut handle = storage.open(&path)?;
            let mut buf = vec![0u8; 64 * 1024];

            loop {
                let n = handle.read(&mut buf)?;

                if n == 0 {
                    return Ok(());
                }

                if sender
                    .blocking_send(Ok(Bytes::copy_from_slice(&buf[..n])))
                    .is_err()
                {
                    // The receiving half is gone -- the client hung up, or the
                    // body was dropped for some other reason. Nobody is left
                    // to read more.
                    return Ok(());
                }
            }
        })();

        if let Err(error) = outcome {
            let _ = sender.blocking_send(Err(error));
        }

        let _ = storage.remove(&path);
    });

    ExportStream { receiver }
}

/// The async half of [`export_stream`]: a channel receiver wearing a `Stream`
/// impl, since `tokio::sync::mpsc::Receiver` does not implement one itself.
struct ExportStream {
    receiver: tokio::sync::mpsc::Receiver<std::io::Result<Bytes>>,
}

impl Stream for ExportStream {
    type Item = std::io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut PollContext<'_>) -> Poll<Option<Self::Item>> {
        self.get_mut().receiver.poll_recv(cx)
    }
}

/// Stream several rendered files out as one zip archive, the multi-item twin
/// of [`export_stream`]: each entry is read back through `storage` a block at
/// a time by [`crate::tracks::export::zip_stream`], so the archive -- like
/// every entry inside it -- is never resident in memory at once, on either
/// side. Every scratch file in `files` is removed, also through `storage`,
/// once nothing will read it again -- the archive finishes, a read or write
/// fails, or the client hangs up.
fn export_zip_stream(
    storage: Arc<dyn Storage>,
    files: Vec<crate::tracks::export::RenderedFile>,
) -> impl Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    let (sender, receiver) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);

    blocking::spawn("track-export-zip-stream", move || {
        let outcome = crate::tracks::export::zip_stream(
            &*storage,
            &files,
            ChannelWriter {
                sender: sender.clone(),
            },
        );

        if let Err(error) = outcome {
            let error = std::io::Error::other(error.to_string());
            let _ = sender.blocking_send(Err(error));
        }

        for file in &files {
            let _ = storage.remove(&file.path);
        }
    });

    ExportStream { receiver }
}

/// A [`std::io::Write`] that hands each write to the async response body over
/// a channel as it happens -- the write-side counterpart of the blocking read
/// loop [`export_stream`] already uses, so [`export_zip_stream`]'s archive is
/// sent as it is built rather than assembled ahead of time.
struct ChannelWriter {
    sender: tokio::sync::mpsc::Sender<std::io::Result<Bytes>>,
}

impl std::io::Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self
            .sender
            .blocking_send(Ok(Bytes::copy_from_slice(buf)))
            .is_err()
        {
            // The receiving half is gone -- the client hung up, or the body
            // was dropped for some other reason. Stop building the archive;
            // nobody is left to read the rest of it.
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "the receiver is gone",
            ));
        }

        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Render every item of a selection to its own scratch file on real storage,
/// keeping what came out and why the rest did not -- the file-backed twin of
/// what used to render into memory, so a bundle of several items is never
/// fully resident either (d97bac75).
///
/// **One item failing is not the selection failing.** Rendering used to stop at
/// the first error and hand back nothing, so one lane of notes among a dozen
/// takes cost all twelve; what rendered is the person's work and is kept
/// whatever happened beside it.
pub(crate) fn gather_to_files(
    shared: &crate::shared::Shared,
    storage: &dyn Storage,
    directory: &std::path::Path,
    tracks: &[api::TrackId],
    snippets: &[api::SnippetId],
) -> (Vec<crate::tracks::export::RenderedFile>, Vec<Refused>) {
    let mut rendered = Vec::new();
    let mut refused = Vec::new();

    for &track_id in tracks {
        let path = directory.join(crate::tracks::export::temp_export_name());

        match crate::tracks::export::render_to_file(shared, track_id, storage, &path) {
            Ok(Some(name)) => rendered.push(crate::tracks::export::RenderedFile { name, path }),
            Ok(None) => {}
            Err(error) => refused.push(Refused::of(track_id, &error)),
        }
    }

    for &snippet_id in snippets {
        let path = directory.join(crate::tracks::export::temp_export_name());

        match crate::tracks::export::take_to_file(shared, snippet_id, storage, &path) {
            Ok(Some(name)) => rendered.push(crate::tracks::export::RenderedFile { name, path }),
            Ok(None) => {}
            Err(error) => refused.push(Refused::of(snippet_id, &error)),
        }
    }

    (rendered, refused)
}

/// Why one item of an export selection produced no file.
pub(crate) enum Refused {
    /// Something the caller asked for and can do something about, in words
    /// meant for them.
    Told(String),
    /// Anything else. A path, an io error or a corrupt file is a fault rather
    /// than an answer, so it goes to the log and the caller is told only that
    /// the export failed.
    Hidden,
}

impl Refused {
    /// Classify one item's error, logging the ones that must not be quoted
    /// back. `item` names the thing only in the log, because a refusal worth
    /// quoting already carries what the person called it.
    pub(crate) fn of(item: impl fmt::Display, error: &anyhow::Error) -> Self {
        if let Some(reason) = error.downcast_ref::<crate::tracks::export::MidiTakeUnsupported>() {
            return Refused::Told(reason.to_string());
        }

        tracing::error!("Export failed for {item}: {error}");
        Refused::Hidden
    }

    /// What to say when nothing rendered at all: every refusal's own words
    /// where every one of them has some, and nothing where any single fault is
    /// in the list - one unquotable error makes the whole answer generic
    /// rather than a partial account with a hole in it.
    pub(crate) fn answer(refused: &[Refused]) -> Option<String> {
        if refused.is_empty() {
            return None;
        }

        let mut said = Vec::with_capacity(refused.len());

        for one in refused {
            let Refused::Told(reason) = one else {
                return None;
            };

            said.push(reason.as_str());
        }

        Some(said.join("\n"))
    }
}

/// Where this process is listening, and what it was told to listen on.
#[derive(Debug, Default, Clone)]
pub struct Launched {
    pub bind: Option<api::Bind>,
    pub overridden: bool,
    /// Save a stored address without moving to it; see
    /// [`crate::Application::with_pinned_ports`].
    pub pinned: bool,
    pub satellite: bool,
    /// Addresses offered in place of the machine's interfaces; see
    /// [`crate::Application::with_interfaces`].
    pub interfaces: Option<Vec<system::Interface>>,
}

struct Bound {
    bound: tokio::sync::watch::Receiver<moving::Serving>,
    launched: Option<api::Bind>,
    overridden: bool,
    satellite: bool,
    interfaces: Option<Vec<system::Interface>>,
}

/// Says, once it is dropped, that this server is going away.
struct Closing(tokio::sync::watch::Sender<bool>);

impl Drop for Closing {
    fn drop(&mut self) {
        let _ = self.0.send(true);
    }
}

/// Set up the server that interacts with livemix.
#[allow(clippy::too_many_arguments)] // each argument is a distinct part of the setup
pub async fn serve(
    shared: Shared,
    engine: Arc<crate::network::Engine>,
    taking: crate::network::Offer,
    autostart: Option<Arc<autostart::Autostart>>,
    launched: Launched,
    stopping: crate::application::Stopping,
    serve_dir: Option<PathBuf>,
    listener: TcpListener,
    deferrable_channels: crate::application::DeferrableChannels,
    protocol_version: Option<u32>,
    protocol_probe: bool,
) -> Result<()> {
    let guard = origin::Guard::from_env()?;

    let (serving, listening) = tokio::sync::watch::channel(moving::Serving {
        address: listener.local_addr()?.to_string(),
        bind: launched.bind.clone(),
    });

    let moved = shared.clone();

    let bound = Arc::new(Bound {
        bound: listening,
        launched: launched.bind,
        overridden: launched.overridden,
        satellite: launched.satellite,
        interfaces: launched.interfaces,
    });

    let (closing, closed) = tokio::sync::watch::channel(false);
    let _closing = Closing(closing);
    let peaks = Arc::new(crate::tracks::peaks::Cache::with_operations(
        shared.shared().recording_operations(),
    ));

    let router = common_routes(
        Router::new(),
        WebState {
            shared,
            engine,
            taking,
            autostart,
            closed,
            bound: bound.clone(),
            stopping,
            peaks,
            deferrable_channels,
            protocol_version,
            protocol_probe,
        },
    );

    #[cfg(feature = "bundle")]
    let router = router.fallback(axum::routing::get(crate::bundle::handler));

    let router = match serve_dir {
        Some(root) => {
            tracing::info!(root = %root.display(), "Serving frontend from disk");

            router.fallback(axum::routing::get(move |uri| {
                crate::serve_dir::handler(root.clone(), uri)
            }))
        }
        None => router,
    };

    let router = router.layer(axum::middleware::from_fn_with_state(guard, origin::check));

    tracing::info!("Listening on http://{}", bound.bound.borrow().address);

    let (asked, wanted) = tokio::sync::watch::channel(None);

    let _wanted =
        (!launched.overridden && !launched.pinned).then(|| moving::watch_wanted(moved, asked));

    let listener = moving::Moving::new(listener, wanted, serving);

    let service = router.into_make_service_with_connect_info::<origin::Connection>();
    axum::serve(listener, service).await?;
    Ok(())
}

/// The socket, bound to the origin of the change currently being reported.
struct Reporting<'a> {
    server: &'a mut ws::Server<axum08::AxumServer, MyHandler>,
    origin: ChannelId,
}

impl Reporting<'_> {
    /// Report a change, attributed to whoever asked for it.
    #[inline]
    fn broadcast<T>(&mut self, event: T) -> Result<(), ws::Error>
    where
        T: musli_web::api::Event,
    {
        self.server.broadcast_from(event, self.origin)
    }

    /// The socket itself, for the one thing the drain does that is not a report
    /// of a change: putting this client into a session states what that session
    /// is showing, and the client it is stated to is waiting to be told.
    #[inline]
    fn socket(&mut self) -> &mut ws::Server<axum08::AxumServer, MyHandler> {
        &mut *self.server
    }
}

/// One parameter, or why there is none, as the socket answers it.
fn param_response(result: Result<api::Param, shared::ParamError>) -> api::ParamResponse {
    match result {
        Ok(param) => api::ParamResponse {
            param: Some(param),
            error: None,
        },
        Err(error) => api::ParamResponse {
            param: None,
            error: Some(error.to_string()),
        },
    }
}

fn track_event(track_id: api::TrackId, t: &shared::Track) -> api::StateEvent {
    api::StateEvent::TrackUpdated(api::TrackUpdatedEvent {
        track_id,
        order: t.order,
        target: t.target,
        insertion: t.insertion,
        playback_insertion: t.playback_insertion,
        audio_layout: t.audio_layout,
        channels: t.channels,
        feed: t.feed,
        fold: t.fold,
        capture: t.capture,
        armed: t.state.armed,
        gain: t.state.gain,
        muted: t.state.muted,
        soloed: t.state.soloed,
    })
}

/// The wire form of one recording.
fn recording_event(shared: &shared::SharedState<'_>, r: &shared::Recording) -> api::StateEvent {
    api::StateEvent::RecordingUpdated(api::RecordingUpdatedEvent {
        recording_id: r.id,
        file: r.file.clone(),
        rate: r.rate,
        signal: r.signal,
        channels: r.channels,
        format: r.format,
        frames: r.frames,
        revision: r.revision,
        started: r.started,
        name: r.library_name().to_owned(),
        folder: r.library_folder().to_owned(),
        problem: recording_problem(shared, r),
        removed: r.removed,
        project: r.project,
    })
}

/// **Whether `recording` looks broken, checked the two ways that can be
/// true.** A live take whose own start, write, or finish just failed on
/// the disk side carries that regardless of whether its file exists --
/// see `crate::tracks::store` and `Shared::set_recording_problem` --
/// checked first since it is the more specific fact; only once that
/// says nothing does this fall back to [`recording_file_problem`]'s
/// cheap existence check.
fn recording_problem(
    shared: &shared::SharedState<'_>,
    recording: &shared::Recording,
) -> Option<api::ActionRefusal> {
    shared
        .recording_problem(recording.id)
        .or_else(|| recording_file_problem(shared, recording))
}

async fn handler(
    ws: WebSocketUpgrade,
    State(WebState {
        shared,
        autostart,
        closed: _,
        engine: _,
        taking,
        bound,
        stopping,
        peaks,
        deferrable_channels,
        protocol_version,
        protocol_probe,
    }): State<WebState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    fn server_updates(
        server: &mut ws::Server<axum08::AxumServer, MyHandler>,
        client: &SharedClient,
    ) -> Result<()> {
        let shared = client.shared();

        while let Some((origin, ev)) = client.next() {
            let server = &mut Reporting {
                server: &mut *server,
                origin,
            };

            match ev {
                ClientEvent::ConfigChanged(key) => {
                    let config = shared.config().lock();

                    if let Some(payload) = config.get(&key) {
                        server.broadcast(config_event(
                            key,
                            payload.clone(),
                            api::ConfigScope::Global,
                        ))?;
                    }
                }
                ClientEvent::ConfigRemoved(key) => {
                    server.broadcast(api::StateEvent::ConfigRemoved(api::ConfigRemovedEvent {
                        key,
                        scope: api::ConfigScope::Global,
                    }))?;
                }
                ClientEvent::SessionSettingRemoved(session_id, key) => {
                    if client.session() != Some(session_id) {
                        continue;
                    }

                    server.broadcast(api::StateEvent::ConfigRemoved(api::ConfigRemovedEvent {
                        key,
                        scope: api::ConfigScope::Session,
                    }))?;
                }
                ClientEvent::SessionUpdated(session_id) => {
                    let sessions = shared.sessions().lock();

                    let Some(session) = sessions.get(&session_id) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::SessionUpdated(
                        api::SessionUpdatedEvent { session_id },
                    ))?;

                    for field in api::ConfigField::SESSION {
                        if let Some(value) = session.config(field) {
                            server.broadcast(session_config_event(session_id, field, value))?;
                        }
                    }
                }
                ClientEvent::SessionConfigChanged(session_id, key) => {
                    let sessions = shared.sessions().lock();

                    let Some(value) = sessions.get(&session_id).and_then(|s| {
                        api::ConfigField::from_key(&key).and_then(|field| s.config(field))
                    }) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::SessionConfigUpdated(
                        api::SessionConfigUpdatedEvent {
                            session_id,
                            key,
                            value,
                        },
                    ))?;
                }
                ClientEvent::SessionRemoved(session_id) => {
                    server.broadcast(api::StateEvent::SessionRemoved(
                        api::SessionRemovedEvent { session_id },
                    ))?;

                    if client.session() == Some(session_id) {
                        join_session(server.socket(), client, api::SessionId::DEFAULT)?;
                    }
                }
                ClientEvent::SessionSettingChanged(session_id, key) => {
                    if client.session() != Some(session_id) {
                        continue;
                    }

                    let payload = shared
                        .session_config()
                        .lock()
                        .get(&session_id)
                        .and_then(|settings| settings.get(&key))
                        .cloned();

                    if let Some(payload) = payload {
                        server.broadcast(config_event(key, payload, api::ConfigScope::Session))?;
                    }
                }
                ClientEvent::SessionPresenceChanged => {
                    server.broadcast(api::StateEvent::SessionsPresence(
                        api::SessionsPresenceEvent {
                            counts: shared.session_presence(),
                        },
                    ))?;
                }
                ClientEvent::MidiPanic => {}
                ClientEvent::PeersChanged => {
                    server.broadcast(api::StateEvent::Peers(api::PeersEvent {
                        peers: shared.peer_states(),
                    }))?;
                }
                ClientEvent::MidiLearnChanged => {
                    server.broadcast(api::StateEvent::MidiLearn(api::MidiLearnEvent {
                        control: shared.midi_learning(),
                    }))?;
                }
                ClientEvent::JoinSession(session_id) => {
                    join_session(server.socket(), client, session_id)?;
                }
                ClientEvent::PortUpdated(port_id) | ClientEvent::PortCarriesChanged(port_id) => {
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(port_id) else {
                        continue;
                    };

                    server.broadcast(port_event(port_id, p))?;

                    if matches!(ev, ClientEvent::PortCarriesChanged(_)) {
                        continue;
                    }

                    for field in api::ConfigField::PORT {
                        if let Some(value) = p.config(field) {
                            server.broadcast(port_config_event(port_id, field, value))?;
                        }
                    }
                }
                ClientEvent::PortConfigChanged(port_id, key)
                | ClientEvent::PortConfigRemoved(port_id, key) => {
                    let ports = shared.shared_ports();

                    let Some(value) = ports.get(port_id).and_then(|p| {
                        let field = api::ConfigField::from_key(&key)?;
                        p.config(field).or_else(|| cleared(field))
                    }) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::PortConfigUpdated(
                        api::PortConfigUpdatedEvent {
                            port_id,
                            key,
                            value,
                        },
                    ))?;
                }
                ClientEvent::BusConfigChanged(bus_id, key)
                | ClientEvent::BusConfigRemoved(bus_id, key) => {
                    let buses = shared.shared_buses();

                    let Some(value) = buses.get(&bus_id).and_then(|b| {
                        let field = api::ConfigField::from_key(&key)?;
                        b.config(field).or_else(|| cleared(field))
                    }) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::BusConfigUpdated(
                        api::BusConfigUpdatedEvent { bus_id, key, value },
                    ))?;
                }
                ClientEvent::PortRemoved(port_id) => {
                    server.broadcast(api::StateEvent::PortRemoved(api::PortRemovedEvent {
                        port_id,
                    }))?;
                }
                ClientEvent::BusUpdated(bus_id) | ClientEvent::BusCarriesChanged(bus_id) => {
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    server.broadcast(bus_event(bus_id, bus))?;

                    if matches!(ev, ClientEvent::BusCarriesChanged(_)) {
                        continue;
                    }

                    for field in api::ConfigField::BUS {
                        if let Some(value) = bus.config(field) {
                            server.broadcast(bus_config_event(bus_id, field, value))?;
                        }
                    }
                }
                ClientEvent::BusRemoved(bus_id) => {
                    server
                        .broadcast(api::StateEvent::BusRemoved(api::BusRemovedEvent { bus_id }))?;
                }
                ClientEvent::BusInputUpdated(bus_id, from_port) => {
                    let buses = shared.shared_buses();

                    let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&from_port)) else {
                        continue;
                    };

                    server.broadcast(bus_input_event(bus_id, from_port, bi))?;
                }
                ClientEvent::BusOutputUpdated(bus_id, to_port) => {
                    let buses = shared.shared_buses();

                    let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&to_port)) else {
                        continue;
                    };

                    server.broadcast(bus_output_event(bus_id, to_port, bo))?;
                }
                ClientEvent::PortOutputUpdated(from_port, to_port) => {
                    let ports = shared.ports().lock();

                    let Some(&output) = ports.get(&from_port).and_then(|p| p.outputs.get(&to_port))
                    else {
                        continue;
                    };

                    server.broadcast(port_output_event(from_port, to_port, output))?;
                }
                ClientEvent::PortsReordered => {
                    let ports = shared.ports().lock();

                    server.broadcast(api::StateEvent::PortsOrdered(api::PortsOrderedEvent {
                        orders: ports.values().map(|p| (p.id, p.order)).collect(),
                    }))?;
                }
                ClientEvent::PortPlayerChanged(_) => {}
                ClientEvent::BusesReordered => {
                    let buses = shared.shared_buses();

                    server.broadcast(api::StateEvent::BusesOrdered(api::BusesOrderedEvent {
                        orders: buses.values().map(|b| (b.id, b.order)).collect(),
                    }))?;
                }
                ClientEvent::DcaUpdated(dca_id) => {
                    let dcas = shared.dcas().lock();

                    let Some(dca) = dcas.get(&dca_id) else {
                        continue;
                    };

                    server.broadcast(dca_event(dca_id, dca))?;

                    for field in api::ConfigField::DCA {
                        if let Some(value) = dca.config(field) {
                            server.broadcast(dca_config_event(dca_id, field, value))?;
                        }
                    }
                }
                ClientEvent::DcaConfigChanged(dca_id, key)
                | ClientEvent::DcaConfigRemoved(dca_id, key) => {
                    let dcas = shared.dcas().lock();

                    let Some(value) = dcas.get(&dca_id).and_then(|d| {
                        let field = api::ConfigField::from_key(&key)?;
                        d.config(field).or_else(|| cleared(field))
                    }) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::DcaConfigUpdated(
                        api::DcaConfigUpdatedEvent { dca_id, key, value },
                    ))?;
                }
                ClientEvent::DcaRemoved(dca_id) => {
                    server
                        .broadcast(api::StateEvent::DcaRemoved(api::DcaRemovedEvent { dca_id }))?;
                }
                ClientEvent::DcasReordered => {
                    let dcas = shared.dcas().lock();

                    server.broadcast(api::StateEvent::DcasOrdered(api::DcasOrderedEvent {
                        orders: dcas.values().map(|d| (d.id, d.order)).collect(),
                    }))?;
                }
                ClientEvent::DcaAssigned(dca_id, target, assigned) => {
                    server.broadcast(api::StateEvent::DcaAssigned(api::DcaAssignedEvent {
                        dca_id,
                        target,
                        assigned,
                    }))?;
                }
                ClientEvent::TrackUpdated(track_id) => {
                    let tracks = shared.tracks().lock();

                    let Some(track) = tracks.get(&track_id) else {
                        continue;
                    };

                    server.broadcast(track_event(track_id, track))?;

                    for field in api::ConfigField::TRACK {
                        if let Some(value) = track.config(field) {
                            server.broadcast(track_config_event(track_id, field, value))?;
                        }
                    }
                }
                ClientEvent::TrackConfigChanged(track_id, key)
                | ClientEvent::TrackConfigRemoved(track_id, key) => {
                    let tracks = shared.tracks().lock();

                    let Some(track) = tracks.get(&track_id) else {
                        continue;
                    };

                    let Some(field) = api::ConfigField::from_key(&key) else {
                        continue;
                    };

                    // Only `ConfigField::TRACK` travels one key at a time; the
                    // rest of what a track stores -- its playback point among
                    // them -- is carried by the track's own event, so that is
                    // what a change to one of those sends.
                    if !api::ConfigField::TRACK.contains(&field) {
                        server.broadcast(track_event(track_id, track))?;
                        continue;
                    }

                    if let Some(value) = track.config(field).or_else(|| cleared(field)) {
                        server.broadcast(track_config_event(track_id, field, value))?;
                    }
                }
                ClientEvent::TrackRemoved(track_id) => {
                    server.broadcast(api::StateEvent::TrackRemoved(api::TrackRemovedEvent {
                        track_id,
                    }))?;
                }
                ClientEvent::TracksReordered => {
                    let tracks = shared.tracks().lock();

                    server.broadcast(api::StateEvent::TracksOrdered(api::TracksOrderedEvent {
                        orders: tracks.values().map(|t| (t.id, t.order)).collect(),
                    }))?;
                }
                ClientEvent::SnippetUpdated(snippet_id) => {
                    let tracks = shared.tracks().lock();

                    let Some((track_id, snippet)) = tracks
                        .values()
                        .find_map(|t| t.snippets.get(&snippet_id).map(|s| (t.id, s)))
                    else {
                        continue;
                    };

                    server.broadcast(snippet_event(track_id, snippet))?;
                }
                ClientEvent::HistoryChanged => {}
                ClientEvent::BusPlayerChanged(_) => {}
                ClientEvent::SnippetRemoved(track_id, snippet_id) => {
                    server.broadcast(api::StateEvent::SnippetRemoved(
                        api::SnippetRemovedEvent {
                            snippet_id,
                            track_id,
                        },
                    ))?;
                }
                ClientEvent::RecordingUpdated(recording_id) => {
                    let Some(recording) = shared.recording(recording_id) else {
                        continue;
                    };

                    server.broadcast(recording_event(&shared, &recording))?;
                }
                ClientEvent::RecordingRemoved(recording_id) => {
                    server.broadcast(api::StateEvent::RecordingRemoved(
                        api::RecordingRemovedEvent { recording_id },
                    ))?;
                }
                ClientEvent::LibraryFoldersChanged => {
                    server.broadcast(api::StateEvent::LibraryFolders)?;
                }
                ClientEvent::ProjectUpdated(project_id) => {
                    let Some(listed) = shared
                        .projects()
                        .lock()
                        .get(&project_id)
                        .map(shared::Project::listed)
                    else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::ProjectUpdated(listed))?;
                }
                ClientEvent::ProjectFoldersChanged => {
                    server.broadcast(api::StateEvent::ProjectFolders)?;
                }
                ClientEvent::ProjectRemoved(project_id) => {
                    server.broadcast(api::StateEvent::ProjectRemoved(
                        api::ProjectRemovedEvent { project_id },
                    ))?;
                }
                ClientEvent::CurrentProjectChanged => {
                    server.broadcast(api::StateEvent::CurrentProjectUpdated(
                        api::CurrentProjectEvent {
                            project: shared.current_project(),
                        },
                    ))?;
                    server.broadcast(api::StateEvent::Library(shared.open_library()))?;
                }
                ClientEvent::TransportChanged => {
                    server.broadcast(transport_event(&shared))?;
                }
                ClientEvent::GraphLinkUpdated(_, id) => {
                    let graph_links = shared.graph_links().lock();

                    let Some(gl) = graph_links.get(&id) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::GraphLinkUpdated(
                        api::GraphLinkUpdatedEvent {
                            id,
                            port: gl.port,
                            target: gl.target,
                            direction: gl.direction,
                            rule: gl.rule.clone(),
                            enabled: gl.enabled,
                            exclusive: gl.exclusive,
                            failed: gl.failed,
                            links_itself: gl.links_itself,
                            also_linked: gl.also_linked.clone(),
                        },
                    ))?;
                }
                ClientEvent::GraphLinkRemoved(_, id) => {
                    server.broadcast(api::StateEvent::GraphLinkRemoved(
                        api::GraphLinkRemovedEvent { id },
                    ))?;
                }
                ClientEvent::GraphLinkReapplied(_)
                | ClientEvent::VirtualInstrumentReady
                | ClientEvent::AuditionReady => {}
                ClientEvent::GraphNodeUpdated(node) => {
                    server.broadcast(api::StateEvent::GraphNodeUpdated(node))?;
                }
                ClientEvent::GraphNodeRemoved(id) => {
                    server.broadcast(api::StateEvent::GraphNodeRemoved(
                        api::GraphObjectRemovedEvent { id },
                    ))?;
                }
                ClientEvent::GraphPortUpdated(port) => {
                    server.broadcast(api::StateEvent::GraphPortUpdated(port))?;
                }
                ClientEvent::GraphPortRemoved(id) => {
                    server.broadcast(api::StateEvent::GraphPortRemoved(
                        api::GraphObjectRemovedEvent { id },
                    ))?;
                }
                ClientEvent::ForeignLinksChanged => {
                    let links = shared.foreign_links().lock().clone();

                    server.broadcast(api::StateEvent::ForeignLinksUpdated(
                        api::ForeignLinksEvent { links },
                    ))?;
                }
                ClientEvent::SharedDevicesChanged => {
                    let devices = shared.shared_devices().lock().clone();

                    server.broadcast(api::StateEvent::SharedDevicesUpdated(
                        api::SharedDevicesEvent { devices },
                    ))?;
                }
                ClientEvent::PluginsChanged(host) => {
                    let plugins = shared.plugins().lock();

                    if let Some(chain) = plugins.get(&host) {
                        for p in chain {
                            server.broadcast(plugin_event(host, p))?;
                        }
                    }
                }
                ClientEvent::PluginAdded(host, plugin_id)
                | ClientEvent::PluginSettingChanged {
                    host, plugin_id, ..
                } => {
                    let plugins = shared.plugins().lock();

                    if let Some(plugin) = plugins
                        .get(&host)
                        .and_then(|chain| chain.iter().find(|p| p.id == plugin_id))
                    {
                        server.broadcast(plugin_event(host, plugin))?;
                    }
                }
                ClientEvent::PluginRemoved(host, id) => {
                    server.broadcast(api::StateEvent::PluginRemoved(api::PluginRemovedEvent {
                        host,
                        id,
                    }))?;
                }
                ClientEvent::AnalyzerSettingChanged { .. }
                | ClientEvent::AnalyzerViewRemoved { .. }
                | ClientEvent::PluginOutViewChanged { .. }
                | ClientEvent::PluginOutViewRemoved { .. }
                | ClientEvent::ForceQuantum { .. } => {}
            }
        }

        if let Some(origin) = client.take_state_dirty() {
            let server = &mut Reporting {
                server: &mut *server,
                origin,
            };

            let ports = shared.ports().lock();

            for p in ports.values() {
                server.broadcast(port_event(p.id, p))?;

                for field in api::ConfigField::PORT {
                    if let Some(value) = p.config(field) {
                        server.broadcast(port_config_event(p.id, field, value))?;
                    }
                }
            }

            for p in ports.values() {
                for (&to, &output) in p.outputs.iter() {
                    server.broadcast(port_output_event(p.id, to, output))?;
                }
            }

            drop(ports);

            let buses = shared.shared_buses();

            for b in buses.values() {
                server.broadcast(bus_event(b.id, b))?;

                for field in api::ConfigField::BUS {
                    if let Some(value) = b.config(field) {
                        server.broadcast(bus_config_event(b.id, field, value))?;
                    }
                }

                for (&port, bi) in b.inputs.iter() {
                    server.broadcast(bus_input_event(b.id, port, bi))?;
                }

                for (&port, bo) in b.outputs.iter() {
                    server.broadcast(bus_output_event(b.id, port, bo))?;
                }
            }

            drop(buses);

            let dcas = shared.dcas().lock();

            for d in dcas.values() {
                server.broadcast(dca_event(d.id, d))?;

                for field in api::ConfigField::DCA {
                    if let Some(value) = d.config(field) {
                        server.broadcast(dca_config_event(d.id, field, value))?;
                    }
                }
            }

            drop(dcas);

            let plugins = shared.plugins().lock();

            for (&host, chain) in plugins.iter() {
                for p in chain {
                    server.broadcast(plugin_event(host, p))?;
                }
            }

            drop(plugins);

            let tracks = shared.tracks().lock();

            for t in tracks.values() {
                server.broadcast(track_event(t.id, t))?;

                for field in api::ConfigField::TRACK {
                    if let Some(value) = t.config(field) {
                        server.broadcast(track_config_event(t.id, field, value))?;
                    }
                }
            }
        }

        Ok(())
    }

    /// Wait for a held-back connection's ports and buses to be released, or
    /// never resolve at all where nothing was held back -- so a `select!`
    /// arm built on this only ever fires for the one connection a test armed.
    async fn wait_for_release(held: Option<&tokio::sync::Notify>) {
        match held {
            Some(notify) => notify.notified().await,
            None => std::future::pending().await,
        }
    }

    /// The wire form of a port's columns. Its configuration travels separately,
    /// one event per key.
    fn port_event(port_id: api::PortId, p: &shared::Port) -> api::StateEvent {
        api::StateEvent::PortUpdated(api::PortUpdatedEvent {
            direction: p.direction,
            port_id,
            order: p.order,
            kind: p.kind,
            midi_enabled: p.midi_enabled,
            carries: p.carries,
            controllers: p.controllers.clone(),
            gain: p.state.gain,
            trim: p.trim,
            output_gain: p.output_gain,
            output_delay: p.output_delay,
            report_latency: p.report_latency,
            auto_output_delay: p.auto_output_delay,
            polarity: p.polarity,
            balance: p.balance,
            mute: p.state.mute,
            solo: p.state.solo,
            analyze: p.analyze,
            meter: p.meter_insertion,
            monitor: p.monitor,
            record: p.record,
        })
    }

    /// The wire form of a DCA's columns. Its configuration travels separately,
    /// one event per key, exactly as a port's or a bus's does.
    fn dca_event(dca_id: api::DcaId, d: &shared::Dca) -> api::StateEvent {
        api::StateEvent::DcaUpdated(api::DcaUpdatedEvent {
            dca_id,
            order: d.order,
            gain: d.state.gain,
            mute: d.state.mute,
            solo: d.state.solo,
        })
    }

    fn dca_config_event(
        dca_id: api::DcaId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::DcaConfigUpdated(api::DcaConfigUpdatedEvent {
            dca_id,
            key: field.key(),
            value,
        })
    }

    fn port_config_event(
        port_id: api::PortId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::PortConfigUpdated(api::PortConfigUpdatedEvent {
            port_id,
            key: field.key(),
            value,
        })
    }

    /// What a browser is told a setting now holds where nothing is stored for
    /// it: the settings a strip may simply not have, whose absence has to be
    /// said rather than left unsaid, or a browser goes on drawing the old one.
    fn cleared(field: api::ConfigField) -> Option<api::Value> {
        match field {
            api::ConfigField::Color | api::ConfigField::TextColor => {
                Some(api::Value::from(api::Color::EMPTY.to_string()))
            }
            api::ConfigField::StripLayout => Some(api::Value::empty()),
            _ => None,
        }
    }

    /// One application-level setting, whichever set it belongs to.
    fn config_event(
        key: api::ConfigKey,
        value: api::Value,
        scope: api::ConfigScope,
    ) -> api::StateEvent {
        api::StateEvent::ConfigUpdated(api::ConfigUpdatedEvent { key, value, scope })
    }

    fn session_config_event(
        session_id: api::SessionId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::SessionConfigUpdated(api::SessionConfigUpdatedEvent {
            session_id,
            key: field.key(),
            value,
        })
    }

    /// Move this socket into a session and state everything it is showing.
    fn join_session(
        server: &mut ws::Server<axum08::AxumServer, MyHandler>,
        client: &SharedClient,
        session_id: api::SessionId,
    ) -> Result<bool> {
        let shared = client.shared();

        if !shared.sessions().lock().contains_key(&session_id) {
            return Ok(false);
        }

        client.join_session(session_id);

        server.broadcast(api::StateEvent::SessionJoined(api::SessionJoinedEvent {
            session_id,
        }))?;

        {
            let config = shared.session_config().lock();

            if let Some(settings) = config.get(&session_id) {
                for (key, payload) in settings {
                    server.broadcast(config_event(
                        *key,
                        payload.clone(),
                        api::ConfigScope::Session,
                    ))?;
                }
            }
        }

        server.broadcast(api::StateEvent::SessionStated)?;

        Ok(true)
    }

    fn bus_config_event(
        bus_id: api::BusId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::BusConfigUpdated(api::BusConfigUpdatedEvent {
            bus_id,
            key: field.key(),
            value,
        })
    }

    /// The wire form of a bus, which both the event path and the bulk re-sync
    /// broadcast identically.
    fn bus_event(bus_id: api::BusId, bus: &shared::Bus) -> api::StateEvent {
        api::StateEvent::BusUpdated(api::BusUpdatedEvent {
            bus_id,
            order: bus.order,
            kind: bus.kind,
            midi_enabled: bus.midi_enabled,
            carries: bus.carries,
            gain: bus.state.gain,
            balance: bus.balance,
            mute: bus.state.mute,
            solo: bus.state.solo,
            meter: bus.meter_insertion,
            analyze: bus.analyze,
            record: bus.record,
        })
    }

    /// The wire form of one of a track's configuration values.
    fn track_config_event(
        track_id: api::TrackId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::TrackConfigUpdated(api::TrackConfigUpdatedEvent {
            track_id,
            key: field.key(),
            value,
        })
    }

    /// What the playhead is doing, and where takes are written.
    fn transport_event(shared: &shared::SharedState<'_>) -> api::StateEvent {
        api::StateEvent::TransportUpdated(api::TransportEvent {
            transport: shared.transport().load(),
            directory: shared.tracks_directory().display().to_string(),
            pinned: shared.tracks_pinned(),
            peaks_directory: shared.peaks_directory().display().to_string(),
            peaks_pinned: shared.peaks_pinned(),
        })
    }

    /// The wire form of one take.
    fn snippet_event(track_id: api::TrackId, s: &shared::Snippet) -> api::StateEvent {
        api::StateEvent::SnippetUpdated(api::SnippetUpdatedEvent {
            snippet_id: s.id,
            track_id,
            at: s.at,
            ord: s.ord,
            recording: s.recording,
            muted: s.muted,
            parts: s
                .parts
                .iter()
                .map(|part| api::SnippetPart {
                    recording_id: part.recording_id,
                    start: part.start,
                    offset: part.offset,
                    len: part.len,
                    fade_in: part.fade_in,
                    fade_out: part.fade_out,
                    shape: part.shape,
                    fade_shape: part.fade_shape,
                })
                .collect(),
            name: s.name.clone(),
        })
    }

    /// The wire form of one source feeding a bus.
    fn bus_input_event(
        bus_id: api::BusId,
        from_port: api::PortId,
        bi: &shared::BusInput,
    ) -> api::StateEvent {
        api::StateEvent::BusInputUpdated(api::BusInputUpdatedEvent {
            bus_id,
            from_port,
            enabled: bi.enabled,
            gain: bi.state.gain,
            balance: bi.balance,
            mute: bi.state.mute,
            solo: bi.state.solo,
            analyze: bi.analyze,
            meter: bi.meter_insertion,
            insertion: bi.insertion,
            channels: bi.channels,
        })
    }

    /// The wire form of one destination the bus mix is delivered to.
    fn bus_output_event(
        bus_id: api::BusId,
        to_port: api::PortId,
        bo: &shared::BusOutput,
    ) -> api::StateEvent {
        api::StateEvent::BusOutputUpdated(api::BusOutputUpdatedEvent {
            bus_id,
            to_port,
            channels: bo.channels,
        })
    }

    /// The wire form of one direct out: an input delivered straight to an
    /// output, with no bus in between.
    fn port_output_event(
        from_port: api::PortId,
        to_port: api::PortId,
        output: crate::shared::PortOutput,
    ) -> api::StateEvent {
        api::StateEvent::PortOutputUpdated(api::PortOutputUpdatedEvent {
            from_port,
            to_port,
            channels: output.channels,
            insertion: output.insertion,
        })
    }

    /// What the graph clock is doing, gathered from the cells the audio backend
    /// publishes into.
    fn graph_clock_event(client: &SharedClient) -> api::GraphClockEvent {
        let shared = client.shared();
        let clock = shared.graph_clock();
        let settings = clock.settings;

        api::GraphClockEvent {
            quantum: Some(shared.graph_quantum()).filter(|&q| q != 0),
            rate: Some(shared.graph_rate()).filter(|&r| r != 0),
            format: clock.format.map(str::to_owned),
            default_quantum: settings.quantum,
            default_rate: settings.rate,
            forced_quantum: settings.forced_quantum(),
            forced_rate: settings.forced_rate(),
            min_quantum: settings.min_quantum,
            max_quantum: settings.max_quantum,
            quantum_limit: settings.quantum_limit,
            writable: clock.writable,
            realtime_supported: realtime::SUPPORTED,
            realtime_wanted: clock.realtime_wanted,
            realtime: clock.realtime,
            backends: crate::audio_backend_statuses(),
            backend_wanted: clock.backend_wanted,
            backend: clock.backend,
        }
    }

    /// Whether livemix starts with the session, asked of the platform.
    async fn autostart_event(autostart: Option<&Arc<autostart::Autostart>>) -> api::AutostartEvent {
        let Some(autostart) = autostart else {
            return api::AutostartEvent::default();
        };

        match autostart.status().await {
            Ok(status) => api::AutostartEvent {
                supported: status.supported,
                enabled: status.enabled,
            },
            Err(error) => {
                tracing::warn!("Failed to read autostart status: {error}");
                api::AutostartEvent::default()
            }
        }
    }

    /// Where this server is listening, and where else it could be.
    fn server_event(
        bound: &Bound,
        taking: &crate::network::Offer,
        logging: &dyn logging::Log,
    ) -> api::ServerEvent {
        let interfaces = match &bound.interfaces {
            Some(interfaces) => interfaces.clone(),
            None => system::interfaces(),
        };

        let mut addresses = interfaces
            .into_iter()
            .map(|interface| api::ServerAddress {
                loopback: interface.address.is_loopback(),
                name: interface.name,
                address: interface.address.to_string(),
            })
            .collect::<Vec<_>>();

        addresses.sort_by(|a, b| (&a.name, &a.address).cmp(&(&b.name, &b.address)));

        api::ServerEvent {
            bound: bound.bound.borrow().address.clone(),
            binding: bound.bound.borrow().bind.clone(),
            launched: bound.launched.clone(),
            overridden: bound.overridden,
            satellite: bound.satellite,
            addresses,
            logs: logging.directory().map(|dir| dir.display().to_string()),
            datagrams: *taking.borrow(),
        }
    }

    /// The wire form of a plugin instance, settings and all.
    fn plugin_event(host: api::ChainHost, p: &shared::Plugin) -> api::StateEvent {
        api::StateEvent::PluginUpdated(api::PluginUpdatedEvent {
            host,
            id: p.id,
            kind: p.kind,
            name: p.name.clone(),
            insertion: p.insertion,
            order: p.order,
            enabled: p.enabled,
            width: p.width,
            settings: p
                .settings()
                .map(|(key, value)| (key.to_string(), value.clone()))
                .collect(),
            keys: p.keys.clone(),
            ports: p.ports,
            taps: p.taps.clone(),
        })
    }

    #[allow(clippy::too_many_arguments)] // each argument is a distinct part of the connection
    async fn run(
        socket: WebSocket,
        client: SharedClient,
        autostart: Option<Arc<autostart::Autostart>>,
        bound: Arc<Bound>,
        taking: crate::network::Offer,
        stopping: crate::application::Stopping,
        peaks: Arc<crate::tracks::peaks::Cache>,
        deferrable_channels: crate::application::DeferrableChannels,
        protocol_version: Option<u32>,
        protocol_probe: bool,
    ) -> Result<()> {
        let ending = stopping.clone();

        let server = axum08::server(
            socket,
            MyHandler {
                client: client.clone(),
                autostart: autostart.clone(),
                stopping,
                peaks: peaks.clone(),
            },
        )
        .app_version(protocol_version.unwrap_or(0));

        let mut server = match server.connect().await {
            Ok(server) => server,
            Err(error) if error.is_incompatible() => {
                tracing::info!("Turned away a page from another build: {error}");
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };

        let held_channels = deferrable_channels.take();
        client.initialize(held_channels.is_some());
        server.broadcast(api::StateEvent::Connected)?;
        if protocol_probe {
            server.broadcast(api::StateEvent::PortUpdated(api::PortUpdatedEvent {
                direction: api::Direction::Input,
                port_id: api::PortId::new(0xfeed),
                order: 0,
                kind: api::Kind::Mono,
                midi_enabled: false,
                carries: api::Carries::default(),
                controllers: Vec::new(),
                gain: 1.0,
                trim: 1.0,
                output_gain: api::DEFAULT_OUTPUT_GAIN,
                output_delay: 0,
                report_latency: None,
                auto_output_delay: false,
                polarity: api::Polarity::default(),
                balance: 0.0,
                mute: false,
                solo: false,
                analyze: false,
                meter: api::Insertion::default(),
                monitor: false,
                record: false,
            }))?;
        }
        server_updates(&mut server, &client)?;

        let mut last_clock = graph_clock_event(&client);
        server.broadcast(api::StateEvent::GraphClockUpdated(last_clock.clone()))?;

        let mut last_latency = api::LatencyEvent {
            ports: client.shared().port_latency(),
        };
        server.broadcast(api::StateEvent::LatencyUpdated(last_latency.clone()))?;

        let mut last_devices = api::DevicesHealthEvent {
            devices: client.shared().device_health(),
        };

        server.broadcast(api::StateEvent::DevicesHealthUpdated(last_devices.clone()))?;

        let mut last_persist = api::PersistEvent {
            problem: client.shared().persist_problem(),
        };

        server.broadcast(api::StateEvent::PersistUpdated(last_persist))?;

        let mut last_autostart = autostart_event(autostart.as_ref()).await;
        server.broadcast(api::StateEvent::AutostartUpdated(last_autostart))?;

        let mut last_server = server_event(&bound, &taking, client.logging().as_ref());
        server.broadcast(api::StateEvent::ServerUpdated(last_server.clone()))?;

        let (first, history) = client.shared().timings_history();
        let mut timings_seq = first + history.len() as u64;

        server.broadcast(api::StateEvent::TimingsHistory(api::TimingsHistoryEvent {
            first,
            samples: history,
        }))?;

        server.broadcast(api::StateEvent::Started)?;

        let mut operations = peaks.operations.snapshot();
        server.broadcast(api::StateEvent::RecordingOperations(operations.clone()))?;

        let mut operation_updates = time::interval(Duration::from_millis(100));

        let mut samples = Vec::new();
        let mut plugin_levels = Vec::new();
        let mut plotted = Vec::new();
        let mut spectra = SpectraFrame::default();
        let mut timings = time::interval(Duration::from_secs(1));
        let mut channels_held = held_channels.is_some();

        loop {
            tokio::select! {
                _ = operation_updates.tick() => {
                    if peaks.operations.revision() != operations.revision {
                        operations = peaks.operations.snapshot();
                        server.broadcast(api::StateEvent::RecordingOperations(operations.clone()))?;
                    }
                }
                () = client.notified() => {
                    server_updates(&mut server, &client)?;
                }
                () = wait_for_release(held_channels.as_deref()), if channels_held => {
                    client.replay_channels();
                    channels_held = false;
                }
                _ = timings.tick() => {
                    let t = client.shared().get_timings();

                    server.broadcast(api::StateEvent::TimingsUpdated(api::TimingsEvent {
                        sum: t.sum,
                        sum_squares: t.sum_squares,
                        count: t.count,
                        min: t.min,
                        max: t.max,
                        health: t.health,
                    }))?;

                    let (first, windows) = client.shared().timings_since(timings_seq);
                    timings_seq = first + windows.len() as u64;

                    if !windows.is_empty() {
                        server.broadcast(api::StateEvent::TimingsWindows(
                            api::TimingsWindowsEvent { first, samples: windows },
                        ))?;
                    }

                    let devices = api::DevicesHealthEvent {
                        devices: client.shared().device_health(),
                    };

                    if devices != last_devices {
                        last_devices = devices.clone();
                        server.broadcast(api::StateEvent::DevicesHealthUpdated(devices))?;
                    }

                    let persist = api::PersistEvent {
                        problem: client.shared().persist_problem(),
                    };

                    if persist != last_persist {
                        last_persist = persist;
                        server.broadcast(api::StateEvent::PersistUpdated(persist))?;
                    }

                    let clock = graph_clock_event(&client);

                    if clock != last_clock {
                        last_clock = clock.clone();
                        server.broadcast(api::StateEvent::GraphClockUpdated(clock))?;
                    }

                    let latency = api::LatencyEvent {
                        ports: client.shared().port_latency(),
                    };

                    if latency != last_latency {
                        last_latency = latency.clone();
                        server.broadcast(api::StateEvent::LatencyUpdated(latency))?;
                    }

                    let event = autostart_event(autostart.as_ref()).await;

                    if event != last_autostart {
                        last_autostart = event;
                        server.broadcast(api::StateEvent::AutostartUpdated(event))?;
                    }

                    let event = server_event(&bound, &taking, client.logging().as_ref());

                    if event != last_server {
                        last_server = event.clone();
                        server.broadcast(api::StateEvent::ServerUpdated(event))?;
                    }
                }
                _ = client.samples_notified() => {
                    samples.clear();

                    client.take_samples(&mut samples);

                    plugin_levels.clear();
                    client.shared().plotted_plugins(&mut plotted);

                    if !plotted.is_empty() {
                        for chain in client.shared().plugins().lock().values() {
                            for p in chain.iter().filter(|p| p.enabled && plotted.contains(&p.id)) {
                                plugin_levels.push((p.id, p.levels.load()));
                            }
                        }
                    }

                    server.broadcast(api::SamplesBody {
                        samples: samples.clone(),
                        plugins: plugin_levels.clone(),
                        transport: client.shared().transport().load(),
                    })?;
                }
                _ = client.spectra_notified() => {
                    if client.take_spectra(&mut spectra) {
                        let sample_rate = client.shared().graph_rate();
                        let band_count = spectra
                            .iter()
                            .map(|(_, _, _, bands, _)| bands)
                            .filter(|&bands| {
                                (api::MIN_SPECTRUM_BANDS..=api::MAX_SPECTRUM_BANDS)
                                    .contains(&bands)
                            })
                            .max()
                            .unwrap_or(api::DEFAULT_SPECTRUM_BANDS);

                        server.broadcast(api::SpectraBody {
                            sample_rate,
                            bands: (0..band_count)
                                .map(|index| api::spectrum_band(index, band_count, sample_rate))
                                .collect(),
                            spectra: spectra
                                .iter()
                                .filter(|(_, _, _, bands, _)| *bands == band_count)
                                .map(|(target, insertion, channels, _, magnitudes)| api::Spectrum {
                                    target,
                                    insertion,
                                    channels: channels as u32,
                                    magnitudes: magnitudes.to_vec(),
                                })
                                .collect(),
                        })?;
                    }
                }
                result = server.run() => {
                    result?;
                    break;
                }
                _ = ending.asked() => {
                    break;
                }
            }
        }

        Ok(())
    }

    ws.on_upgrade(move |socket: WebSocket| {
        let client = shared.notify_client();
        let span = tracing::info_span!("websocket", ?addr, client.index = client.index());

        let future = async move {
            tracing::trace!("Connection open");

            if let Err(error) = run(
                socket,
                client,
                autostart,
                bound,
                taking,
                stopping,
                peaks,
                deferrable_channels,
                protocol_version,
                protocol_probe,
            )
            .await
            {
                tracing::error!("Failed to broadcast volume update: {error}");

                let mut source = error.source();

                while let Some(e) = source.take() {
                    tracing::error!("Caused by: {e}");
                    source = e.source();
                }
            };

            tracing::trace!("Connection closed");
        };

        future.instrument(span)
    })
}

/// Where a track taps, straight from the request.
///
/// The insertion is passed through exactly as it arrived, sentinel included:
/// [`api::Insertion::Unknown`] is how a reset asks for the point a fresh track
/// on that strip would get, and `set_track_tap` resolves it per strip. This is
/// the one place that must NOT narrow -- a `to_tap()` here answers post-fader
/// for every strip and the resolver never runs.
fn apply_track_tap(shared: &shared::SharedState<'_>, request: api::SetTrackTapRequest) {
    shared.set_track_tap(
        request.track_id,
        request.target,
        request.insertion,
        request.channels,
    );
}

/// Where a track plays back, straight from the request, unnarrowed for the
/// reason in [`apply_track_tap`].
fn apply_track_feed(shared: &shared::SharedState<'_>, request: api::SetTrackFeedRequest) {
    shared.set_track_feed(request.track_id, request.feed);
}

#[derive(Clone)]
struct MyHandler {
    client: SharedClient,
    autostart: Option<Arc<autostart::Autostart>>,
    stopping: crate::application::Stopping,
    peaks: Arc<crate::tracks::peaks::Cache>,
}

impl ws::Handler for MyHandler {
    type Id = api::Request;
    type Response = Result<()>;

    async fn handle(
        &self,
        id: Self::Id,
        incoming: &mut ws::Incoming<'_>,
        outgoing: &mut ws::Outgoing<'_>,
    ) -> Self::Response {
        let shared = self.client.shared_from(incoming.channel());

        match id {
            api::Request::AddPort => {
                let Some(request) = incoming.read::<api::AddPortRequest>() else {
                    return Ok(());
                };

                shared.add_port(request.direction, request.kind, request.midi_enabled);
                outgoing.write(api::Empty);
            }
            api::Request::SetPortConfig => {
                let Some(request) = incoming.read::<api::SetPortConfigRequest>() else {
                    return Ok(());
                };

                shared.set_port_config(request.port_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::SetPortKind => {
                let Some(request) = incoming.read::<api::SetPortKindRequest>() else {
                    return Ok(());
                };

                shared.set_port_kind(request.port_id, request.kind.to_layout());
                outgoing.write(api::Empty);
            }
            api::Request::RemovePort => {
                let Some(request) = incoming.read::<api::RemovePortRequest>() else {
                    return Ok(());
                };

                shared.remove_port(request.port_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderPort => {
                let Some(request) = incoming.read::<api::ReorderPortRequest>() else {
                    return Ok(());
                };

                shared.reorder_port(request.port_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::AddBus => {
                let Some(request) = incoming.read::<api::AddBusRequest>() else {
                    return Ok(());
                };

                shared.add_bus(request.kind, request.midi_enabled);
                outgoing.write(api::Empty);
            }
            api::Request::SetBusConfig => {
                let Some(request) = incoming.read::<api::SetBusConfigRequest>() else {
                    return Ok(());
                };

                shared.set_bus_config(request.bus_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::SetBusKind => {
                let Some(request) = incoming.read::<api::SetBusKindRequest>() else {
                    return Ok(());
                };

                shared.set_bus_kind(request.bus_id, request.kind.to_layout());
                outgoing.write(api::Empty);
            }
            api::Request::RemoveBus => {
                let Some(request) = incoming.read::<api::RemoveBusRequest>() else {
                    return Ok(());
                };

                shared.remove_bus(request.bus_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderBus => {
                let Some(request) = incoming.read::<api::ReorderBusRequest>() else {
                    return Ok(());
                };

                shared.reorder_bus(request.bus_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::AddDca => {
                if incoming.read::<api::AddDcaRequest>().is_none() {
                    return Ok(());
                }

                shared.add_dca();
                outgoing.write(api::Empty);
            }
            api::Request::SetDcaConfig => {
                let Some(request) = incoming.read::<api::SetDcaConfigRequest>() else {
                    return Ok(());
                };

                shared.set_dca_config(request.dca_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveDca => {
                let Some(request) = incoming.read::<api::RemoveDcaRequest>() else {
                    return Ok(());
                };

                shared.remove_dca(request.dca_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderDca => {
                let Some(request) = incoming.read::<api::ReorderDcaRequest>() else {
                    return Ok(());
                };

                shared.reorder_dca(request.dca_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::AssignDca => {
                let Some(request) = incoming.read::<api::AssignDcaRequest>() else {
                    return Ok(());
                };

                shared.assign_dca(request.dca_id, request.target, request.assigned);
                outgoing.write(api::Empty);
            }
            api::Request::SetPortMonitor => {
                let Some(request) = incoming.read::<api::SetPortMonitorRequest>() else {
                    return Ok(());
                };

                shared.set_port_monitor(request.port_id, request.monitor);
                outgoing.write(api::Empty);
            }
            api::Request::UpdateState => {
                let Some(request) = incoming.read::<api::UpdateStateRequest>() else {
                    return Ok(());
                };

                shared.update_state(request.target, move |state| {
                    state.gain = request.gain;
                    state.mute = request.mute;
                    state.solo = request.solo;
                });

                outgoing.write(api::Empty);
            }
            api::Request::SetPortAnalyze => {
                let Some(request) = incoming.read::<api::SetPortAnalyzeRequest>() else {
                    return Ok(());
                };

                shared.set_port_analyze(request.port_id, request.analyze);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusAnalyze => {
                let Some(request) = incoming.read::<api::SetBusAnalyzeRequest>() else {
                    return Ok(());
                };

                shared.set_bus_analyze(request.bus_id, request.analyze);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortMeter => {
                let Some(request) = incoming.read::<api::SetPortMeterRequest>() else {
                    return Ok(());
                };

                shared.set_port_meter_insertion(request.port_id, request.meter.to_tap());

                outgoing.write(api::Empty);
            }
            api::Request::SetPortTrim => {
                let Some(request) = incoming.read::<api::SetPortTrimRequest>() else {
                    return Ok(());
                };

                shared.set_port_trim(request.port_id, request.trim);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortOutputGain => {
                let Some(request) = incoming.read::<api::SetPortOutputGainRequest>() else {
                    return Ok(());
                };

                shared.set_port_output_gain(request.port_id, request.output_gain);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortOutputDelay => {
                let Some(request) = incoming.read::<api::SetPortOutputDelayRequest>() else {
                    return Ok(());
                };

                shared.set_port_output_delay(request.port_id, request.output_delay);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortReportLatency => {
                let Some(request) = incoming.read::<api::SetPortReportLatencyRequest>() else {
                    return Ok(());
                };

                shared.set_port_report_latency(request.port_id, request.report_latency);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortPolarity => {
                let Some(request) = incoming.read::<api::SetPortPolarityRequest>() else {
                    return Ok(());
                };

                shared.set_port_polarity(request.port_id, request.polarity);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortBalance => {
                let Some(request) = incoming.read::<api::SetPortBalanceRequest>() else {
                    return Ok(());
                };

                shared.set_port_balance(request.port_id, request.balance);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputAnalyze => {
                let Some(request) = incoming.read::<api::SetBusInputAnalyzeRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_analyze(request.bus_id, request.from_port, request.analyze);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusBalance => {
                let Some(request) = incoming.read::<api::SetBusBalanceRequest>() else {
                    return Ok(());
                };

                shared.set_bus_balance(request.bus_id, request.balance);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputBalance => {
                let Some(request) = incoming.read::<api::SetBusInputBalanceRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_balance(request.bus_id, request.from_port, request.balance);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputMeter => {
                let Some(request) = incoming.read::<api::SetBusInputMeterRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_meter_insertion(
                    request.bus_id,
                    request.from_port,
                    request.meter.to_chain(),
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputInsertion => {
                let Some(request) = incoming.read::<api::SetBusInputInsertionRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_insertion(
                    request.bus_id,
                    request.from_port,
                    request.insertion.to_tap(),
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputChannels => {
                let Some(request) = incoming.read::<api::SetBusInputChannelsRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_channels(request.bus_id, request.from_port, request.channels);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusOutputChannels => {
                let Some(request) = incoming.read::<api::SetBusOutputChannelsRequest>() else {
                    return Ok(());
                };

                shared.set_bus_output_channels(request.bus_id, request.to_port, request.channels);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortOutputChannels => {
                let Some(request) = incoming.read::<api::SetPortOutputChannelsRequest>() else {
                    return Ok(());
                };

                shared.set_port_output_channels(
                    request.from_port,
                    request.to_port,
                    request.channels,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPortOutputInsertion => {
                let Some(request) = incoming.read::<api::SetPortOutputInsertionRequest>() else {
                    return Ok(());
                };

                shared.set_port_output_insertion(
                    request.from_port,
                    request.to_port,
                    request.insertion.to_tap(),
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetBusMeter => {
                let Some(request) = incoming.read::<api::SetBusMeterRequest>() else {
                    return Ok(());
                };

                shared.set_bus_meter_insertion(request.bus_id, request.meter.to_tap());

                outgoing.write(api::Empty);
            }
            api::Request::AddPlugin => {
                let Some(request) = incoming.read::<api::AddPluginRequest>() else {
                    return Ok(());
                };

                shared.add_plugin(
                    request.host,
                    request.kind,
                    request.insertion.to_chain(),
                    request.position,
                );

                outgoing.write(api::Empty);
            }
            api::Request::RemovePlugin => {
                let Some(request) = incoming.read::<api::RemovePluginRequest>() else {
                    return Ok(());
                };

                shared.remove_plugin(request.host, request.plugin_id);

                outgoing.write(api::Empty);
            }
            api::Request::PlacePlugin => {
                let Some(request) = incoming.read::<api::PlacePluginRequest>() else {
                    return Ok(());
                };

                shared.place_plugin(
                    request.from,
                    request.plugin_id,
                    request.to,
                    request.insertion.to_chain(),
                    request.position,
                    request.transfer,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginEnabled => {
                let Some(request) = incoming.read::<api::SetPluginEnabledRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_enabled(request.host, request.plugin_id, request.enabled);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginSetting => {
                let Some(request) = incoming.read::<api::SetPluginSettingRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_setting(
                    request.host,
                    request.plugin_id,
                    request.key,
                    &request.value,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginKey => {
                let Some(request) = incoming.read::<api::SetPluginKeyRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_key(request.host, request.plugin_id, request.key);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginChainPort => {
                let Some(request) = incoming.read::<api::SetPluginChainPortRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_chain_port(
                    request.host,
                    request.plugin_id,
                    request.side,
                    request.index,
                    request.joined,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginChainChannels => {
                let Some(request) = incoming.read::<api::SetPluginChainChannelsRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_chain_channels(
                    request.host,
                    request.plugin_id,
                    request.side,
                    request.index,
                    request.channels,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginWidth => {
                let Some(request) = incoming.read::<api::SetPluginWidthRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_width(request.host, request.plugin_id, request.width);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginName => {
                let Some(request) = incoming.read::<api::SetPluginNameRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_name(request.host, request.plugin_id, &request.name);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginTap => {
                let Some(request) = incoming.read::<api::SetPluginTapRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_tap(
                    request.host,
                    request.plugin_id,
                    request.output,
                    request.to,
                    request.channels,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetAnalyzerSetting => {
                let Some(request) = incoming.read::<api::SetAnalyzerSettingRequest>() else {
                    return Ok(());
                };

                shared.set_analyzer_setting(
                    self.client.index(),
                    request.view_id,
                    request.target,
                    request.insertion,
                    request.key,
                    &request.value,
                );

                outgoing.write(api::Empty);
            }
            api::Request::WatchArriving => {
                let Some(request) = incoming.read::<api::WatchArrivingRequest>() else {
                    return Ok(());
                };

                self.client.watch_arriving(request.watch);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveAnalyzerView => {
                let Some(request) = incoming.read::<api::RemoveAnalyzerViewRequest>() else {
                    return Ok(());
                };

                shared.remove_analyzer_view(self.client.index(), request.view_id);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginOutView => {
                let Some(request) = incoming.read::<api::SetPluginOutViewRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_out_view(
                    self.client.index(),
                    request.view_id,
                    crate::shared::PluginView {
                        host: request.host,
                        plugin_id: request.plugin_id,
                        levels: request.levels,
                    },
                );

                outgoing.write(api::Empty);
            }
            api::Request::RemovePluginOutView => {
                let Some(request) = incoming.read::<api::RemovePluginOutViewRequest>() else {
                    return Ok(());
                };

                shared.remove_plugin_out_view(self.client.index(), request.view_id);

                outgoing.write(api::Empty);
            }
            api::Request::SetConfig => {
                let Some(request) = incoming.read::<api::SetConfigRequest>() else {
                    return Ok(());
                };

                if !shared.config_write_is_current(
                    self.client.index(),
                    request.scope,
                    request.key,
                    request.seq,
                ) {
                    outgoing.write(api::Empty);
                    return Ok(());
                }

                match request.scope {
                    api::ConfigScope::Global => match api::Controller::id_of(&request.key) {
                        Some(id) => {
                            shared.set_config(api::Controller::key(id), request.value);
                            shared.reconcile_controller_ports();
                        }
                        None => shared.set_config(request.key, request.value),
                    },
                    api::ConfigScope::Session => {
                        if let Some(session_id) = self.client.session() {
                            shared.set_session_setting(session_id, request.key, request.value);
                        }
                    }
                }

                outgoing.write(api::Empty);
            }
            api::Request::RemoveConfig => {
                let Some(request) = incoming.read::<api::RemoveConfigRequest>() else {
                    return Ok(());
                };

                if !shared.config_write_is_current(
                    self.client.index(),
                    request.scope,
                    request.key,
                    request.seq,
                ) {
                    outgoing.write(api::Empty);
                    return Ok(());
                }

                match request.scope {
                    api::ConfigScope::Global => {
                        if let Some(id) = api::Controller::id_of(&request.key) {
                            shared.retire_controller_ports(id);
                        }

                        shared.remove_config(request.key);
                    }
                    api::ConfigScope::Session => {
                        if let Some(session_id) = self.client.session() {
                            shared.remove_session_setting(session_id, request.key);
                        }
                    }
                }

                outgoing.write(api::Empty);
            }
            api::Request::RawConfig => {
                let Some(request) = incoming.read::<api::RawConfigRequest>() else {
                    return Ok(());
                };

                let entries = crate::raw::entries(&shared, self.client.session(), request.target);

                outgoing.write(api::RawConfigResponse {
                    present: entries.is_some(),
                    entries: entries.unwrap_or_default(),
                });
            }
            api::Request::RemoveRaw => {
                let Some(request) = incoming.read::<api::RemoveRawRequest>() else {
                    return Ok(());
                };

                if !crate::raw::remove(&shared, request.target, request.key) {
                    tracing::debug!(target = ?request.target, key = %request.key, "Refused a raw delete");
                }

                outgoing.write(api::Empty);
            }
            api::Request::ExportDesk => {
                let Some(request) = incoming.read::<api::ExportDeskRequest>() else {
                    return Ok(());
                };

                let file = shared.export_desk_with(
                    self.client.session(),
                    &request.sections,
                    request.mixers.as_deref(),
                );

                outgoing.write(api::ExportDeskResponse {
                    json: file.to_json().unwrap_or_default(),
                });
            }
            api::Request::ImportDesk => {
                let Some(request) = incoming.read::<api::ImportDeskRequest>() else {
                    return Ok(());
                };

                let session = self.client.session();

                let (refused, undo) = match api::DeskFile::from_json(&request.json) {
                    Ok(file) => {
                        let undo = shared
                            .export_desk(session, &api::DeskSection::ALL)
                            .to_json()
                            .unwrap_or_default();

                        shared.import_desk(
                            session,
                            &file,
                            &request.sections,
                            request.mode,
                            request.into,
                        );
                        (None, undo)
                    }
                    Err(error) => {
                        tracing::warn!(?error, "Refused a desk file");
                        (Some(api::DeskImportRefusal::from(error)), String::new())
                    }
                };

                outgoing.write(api::ImportDeskResponse { refused, undo });
            }
            api::Request::AddSession => {
                let Some(api::AddSessionRequest) = incoming.read::<api::AddSessionRequest>() else {
                    return Ok(());
                };

                let session_id = shared.add_session();
                outgoing.write(api::AddSessionResponse { session_id });
            }
            api::Request::SetSessionConfig => {
                let Some(request) = incoming.read::<api::SetSessionConfigRequest>() else {
                    return Ok(());
                };

                let result =
                    shared.set_session_config(request.session_id, request.key, request.value);
                let response = match result {
                    Ok(changed) => api::SetSessionConfigResponse {
                        changed,
                        refusal: None,
                    },
                    Err(refusal) => api::SetSessionConfigResponse {
                        changed: false,
                        refusal: Some(refusal),
                    },
                };

                outgoing.write(response);
            }
            api::Request::SendToSession => {
                let Some(request) = incoming.read::<api::SendToSessionRequest>() else {
                    return Ok(());
                };

                let landed =
                    shared.send_to_session(request.session_id, request.item, request.value);

                outgoing.write(api::SendToSessionResponse {
                    refusal: landed.is_none().then_some(if request.item.is_empty() {
                        api::SessionRefusal::Invalid
                    } else {
                        api::SessionRefusal::Missing
                    }),
                    landed,
                });
            }
            api::Request::RemoveSession => {
                let Some(request) = incoming.read::<api::RemoveSessionRequest>() else {
                    return Ok(());
                };

                let removed = shared.remove_session(request.session_id);
                outgoing.write(api::RemoveSessionResponse {
                    removed,
                    refusal: (!removed).then_some(if request.session_id.is_default() {
                        api::SessionRefusal::Protected
                    } else {
                        api::SessionRefusal::Missing
                    }),
                });
            }
            api::Request::JoinSession => {
                let Some(request) = incoming.read::<api::JoinSessionRequest>() else {
                    return Ok(());
                };

                let joined = shared.sessions().lock().contains_key(&request.session_id);
                if joined {
                    self.client
                        .send(ClientEvent::JoinSession(request.session_id));
                }

                outgoing.write(api::JoinSessionResponse {
                    joined,
                    refusal: (!joined).then_some(api::SessionRefusal::Missing),
                });
            }
            api::Request::ForceQuantum => {
                let Some(request) = incoming.read::<api::ForceQuantumRequest>() else {
                    return Ok(());
                };

                let quantum = request.quantum.map(|quantum| {
                    quantum.clamp(api::GraphConfig::MIN_QUANTUM, api::GraphConfig::MAX_QUANTUM)
                });

                let rate = request
                    .rate
                    .map(|rate| rate.clamp(api::GraphConfig::MIN_RATE, api::GraphConfig::MAX_RATE));

                shared.force_clock(quantum, rate);
                outgoing.write(api::Empty);
            }
            api::Request::MidiPanic => {
                shared.midi_panic();
                outgoing.write(api::Empty);
            }
            api::Request::SetVirtualInstrument => {
                let Some(request) = incoming.read::<api::SetVirtualInstrumentRequest>() else {
                    return Ok(());
                };

                shared.set_virtual_instrument(request.enabled);
                outgoing.write(api::Empty);
            }
            api::Request::VirtualNote => {
                let Some(request) = incoming.read::<api::VirtualNoteRequest>() else {
                    return Ok(());
                };

                shared.virtual_note(
                    self.client.index(),
                    request.channel,
                    request.note,
                    request.velocity,
                );
                outgoing.write(api::Empty);
            }
            api::Request::AuditionNote => {
                let Some(request) = incoming.read::<api::AuditionNoteRequest>() else {
                    return Ok(());
                };

                shared.audition_note(
                    self.client.index(),
                    request.track_id,
                    request.note,
                    request.velocity,
                );
                outgoing.write(api::Empty);
            }
            api::Request::SetMidiLearn => {
                let Some(request) = incoming.read::<api::SetMidiLearnRequest>() else {
                    return Ok(());
                };

                match request.control {
                    Some(control) => shared.arm_midi_learn(control, request.binding),
                    None => shared.disarm_midi_learn(),
                }

                outgoing.write(api::Empty);
            }
            api::Request::SetAutostart => {
                let Some(request) = incoming.read::<api::SetAutostartRequest>() else {
                    return Ok(());
                };

                let refusal = match &self.autostart {
                    None => Some(api::AutostartRefusal::Unsupported),
                    Some(autostart) => match autostart.set(request.enabled).await {
                        Ok(()) => None,
                        Err(error) => {
                            tracing::warn!(
                                "Failed to set autostart to {}: {error}",
                                request.enabled
                            );
                            Some(autostart_refusal(error.kind()))
                        }
                    },
                };

                outgoing.write(api::SetAutostartResponse { refusal });
            }
            api::Request::Restart => {
                if incoming.read::<api::RestartRequest>().is_none() {
                    return Ok(());
                }

                match launch_restart() {
                    Ok(gate) => {
                        tracing::info!("Restart requested by a client; child launched");
                        outgoing.write(api::RestartResponse { refusal: None });
                        std::mem::forget(gate);
                        self.stopping.ask(crate::Exit::Quit);
                    }
                    Err(error) => {
                        tracing::warn!("Failed to launch restart child: {error}");
                        outgoing.write(api::RestartResponse {
                            refusal: Some(api::RestartRefusal::LaunchFailed),
                        });
                    }
                }
            }
            api::Request::OpenLogs => {
                if incoming.read::<api::OpenLogsRequest>().is_none() {
                    return Ok(());
                }

                if let Some(dir) = self.client.logging().directory()
                    && dir.is_dir()
                {
                    browser::reveal(&dir);
                }

                outgoing.write(api::Empty);
            }
            api::Request::ListFolders => {
                let Some(request) = incoming.read::<api::ListFoldersRequest>() else {
                    return Ok(());
                };

                let folder = request.folder;

                let response =
                    tokio::task::spawn_blocking(move || crate::folder_list::list_folders(&folder))
                        .await
                        .unwrap_or_else(|error| {
                            tracing::warn!(?error, "Listing folders");
                            api::ListFoldersResponse {
                                refusal: Some(api::ListFoldersRefusal::Unreadable),
                                ..api::ListFoldersResponse::default()
                            }
                        });

                outgoing.write(response);
            }
            api::Request::Logs => {
                let Some(request) = incoming.read::<api::LogsRequest>() else {
                    return Ok(());
                };

                outgoing.write(self.client.logging().since(request.after));
            }
            api::Request::ClientError => {
                let Some(request) = incoming.read::<api::ClientErrorRequest>() else {
                    return Ok(());
                };

                let seq = self.client.logging().client_error(&request.message);
                outgoing.write(api::ClientErrorResponse { seq });
            }
            api::Request::MidiMonitor => {
                let Some(request) = incoming.read::<api::MidiMonitorRequest>() else {
                    return Ok(());
                };

                outgoing.write(shared.midi_monitor(request.after));
            }
            api::Request::ClearMidiMonitor => {
                let Some(api::ClearMidiMonitorRequest) =
                    incoming.read::<api::ClearMidiMonitorRequest>()
                else {
                    return Ok(());
                };

                outgoing.write(api::ClearMidiMonitorResponse {
                    next: shared.clear_midi_monitor(),
                });
            }
            api::Request::ClearControllerState => {
                let Some(request) = incoming.read::<api::ClearControllerStateRequest>() else {
                    return Ok(());
                };

                shared.clear_controller_state(request.subject);
                outgoing.write(api::Empty);
            }
            api::Request::RetiredTakes => {
                if incoming.read::<api::RetiredTakesRequest>().is_none() {
                    return Ok(());
                }

                let takes = open_trash(&shared).await?;

                outgoing.write(api::RetiredTakesResponse {
                    directory: shared.track_files().directory().display().to_string(),
                    takes,
                });
            }
            api::Request::RestoreRetiredTake => {
                let Some(request) = incoming.read::<api::RestoreRetiredTakeRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let origin = incoming.channel();
                let response = tokio::spawn(async move {
                    restore_with_history_of(
                        &server.shared_from(origin),
                        &peaks,
                        request.file,
                        request.recording_id,
                    )
                    .await
                })
                .await
                .unwrap_or(api::RetiredTakeResponse {
                    refusal: Some(api::ActionRefusal::Failed),
                });
                outgoing.write(response);
            }
            api::Request::RemoveRetiredTake => {
                let Some(request) = incoming.read::<api::RemoveRetiredTakeRequest>() else {
                    return Ok(());
                };

                let refusal = remove_trash_entry(&shared, request.file, request.recording_id).await;

                outgoing.write(api::RetiredTakeResponse { refusal });
            }
            api::Request::RemoveRetiredTakes => {
                if incoming.read::<api::RemoveRetiredTakesRequest>().is_none() {
                    return Ok(());
                }

                let refusal = empty_trash(&shared).await;

                outgoing.write(api::RetiredTakeResponse { refusal });
            }
            api::Request::RevealTake => {
                let Some(request) = incoming.read::<api::RevealTakeRequest>() else {
                    return Ok(());
                };

                let directory =
                    (!shared.track_files().is_unset()).then(|| shared.tracks_directory());
                let response = match reveal_take_target(
                    shared.recording(request.recording_id).is_some(),
                    directory,
                ) {
                    Ok(dir) => match browser::reveal(&dir).await {
                        Ok(Ok(())) => api::RevealResponse {
                            revealed: true,
                            refusal: None,
                        },
                        Ok(Err(error)) => {
                            tracing::warn!(?error, "Revealing take folder");
                            api::RevealResponse {
                                revealed: false,
                                refusal: Some(api::RevealRefusal::LaunchFailed),
                            }
                        }
                        Err(error) => {
                            tracing::warn!(?error, "Revealing take folder task");
                            api::RevealResponse {
                                revealed: false,
                                refusal: Some(api::RevealRefusal::LaunchFailed),
                            }
                        }
                    },
                    Err(refusal) => api::RevealResponse {
                        revealed: false,
                        refusal: Some(refusal),
                    },
                };
                outgoing.write(response);
            }
            api::Request::RebuildPeaks => {
                let Some(request) = incoming.read::<api::RebuildPeaksRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let origin = incoming.channel();
                let response = tokio::spawn(async move {
                    let shared = server.shared_from(origin);
                    let response = rebuild_peaks(&shared, &peaks, request.recording_id).await;
                    if response.operation_id.is_none() {
                        shared.add_recording_history(
                            request.recording_id,
                            api::RecordingHistoryAction::Rebuilt,
                            response
                                .refusal
                                .map(|reason| history_outcome(Some(reason)))
                                .unwrap_or(api::RecordingHistoryOutcome::Succeeded),
                            None,
                        );
                    }
                    response
                })
                .await
                .unwrap_or_default();
                outgoing.write(response);
            }
            api::Request::CheckRecording => {
                let Some(request) = incoming.read::<api::CheckRecordingRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let origin = incoming.channel();
                let response = tokio::spawn(async move {
                    check_with_history(&server.shared_from(origin), &peaks, request.recording_id)
                        .await
                })
                .await
                .unwrap_or_default();
                outgoing.write(response);
            }
            api::Request::RepairRecording => {
                let Some(request) = incoming.read::<api::RepairRecordingRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let origin = incoming.channel();
                let response = tokio::spawn(async move {
                    repair_with_history(
                        &server.shared_from(origin),
                        &peaks,
                        request.recording_id,
                        request.accept_loss,
                    )
                    .await
                })
                .await
                .unwrap_or_default();
                outgoing.write(response);
            }
            api::Request::DeleteRecording => {
                let Some(request) = incoming.read::<api::DeleteRecordingRequest>() else {
                    return Ok(());
                };

                let refusal = delete_recording(&shared, request.recording_id).await;

                if let Some(refusal) = refusal {
                    tracing::warn!(?refusal, "Deleting a recording from the disk");
                }

                outgoing.write(api::RetiredTakeResponse { refusal });
            }
            api::Request::ConvertRecording => {
                let Some(request) = incoming.read::<api::ConvertRecordingRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let origin = incoming.channel();
                let response = tokio::spawn(async move {
                    convert_with_history(
                        &server,
                        origin,
                        &peaks,
                        request.recording_id,
                        request.format,
                    )
                    .await
                })
                .await
                .unwrap_or_default();
                outgoing.write(response);
            }
            api::Request::RemoveRecording => {
                let Some(request) = incoming.read::<api::RemoveRecordingRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let origin = incoming.channel();
                let response = tokio::spawn(async move {
                    remove_with_history(&server.shared_from(origin), &peaks, request.recording_id)
                        .await
                })
                .await
                .unwrap_or_default();
                outgoing.write(response);
            }
            api::Request::RelinkRecording => {
                let Some(request) = incoming.read::<api::RelinkRecordingRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let response = tokio::spawn(async move {
                    relink_recording(&server.shared(), &peaks, request).await
                })
                .await
                .unwrap_or_default();
                outgoing.write(response);
            }
            api::Request::Projects => {
                if incoming.read::<api::ProjectsRequest>().is_none() {
                    return Ok(());
                }

                outgoing.write(api::ProjectsResponse {
                    projects: shared.listed_projects(),
                    folders: shared.listed_project_folders(),
                });
            }
            api::Request::SaveProject => {
                let Some(request) = incoming.read::<api::SaveProjectRequest>() else {
                    return Ok(());
                };

                let project_id = shared
                    .save_project(&request.name, project_now())
                    .unwrap_or_default();

                outgoing.write(api::SaveProjectResponse { project_id });
            }
            api::Request::SaveCurrentProject => {
                if incoming.read::<api::SaveCurrentProjectRequest>().is_none() {
                    return Ok(());
                }

                let project_id = shared
                    .save_current_project(project_now())
                    .unwrap_or_default();

                outgoing.write(api::SaveProjectResponse { project_id });
            }
            api::Request::CurrentProject => {
                if incoming.read::<api::CurrentProjectRequest>().is_none() {
                    return Ok(());
                }

                outgoing.write(api::CurrentProjectResponse {
                    project: shared.current_project(),
                });
            }
            api::Request::OpenProject => {
                let Some(request) = incoming.read::<api::OpenProjectRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectResponse::from(
                    shared.open_project(request.project_id),
                ));
            }
            api::Request::RenameProject => {
                let Some(request) = incoming.read::<api::RenameProjectRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectResponse::from(
                    shared.rename_project(request.project_id, &request.name),
                ));
            }
            api::Request::RemoveProject => {
                let Some(request) = incoming.read::<api::RemoveProjectRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectResponse::from(
                    shared.remove_project(request.project_id),
                ));
            }
            api::Request::FileProject => {
                let Some(request) = incoming.read::<api::FileProjectRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectResponse::from(
                    shared.file_project(request.project_id, &request.folder),
                ));
            }
            api::Request::NewProject => {
                let Some(request) = incoming.read::<api::NewProjectRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectResponse::from(
                    shared.new_project(request.keep_layout),
                ));
            }
            api::Request::ExportProject => {
                if incoming.read::<api::ExportProjectRequest>().is_none() {
                    return Ok(());
                }

                let file = shared.export_project();

                let json = match file.to_json() {
                    Ok(json) => json,
                    Err(error) => {
                        tracing::error!(%error, "Could not write the project file");
                        String::new()
                    }
                };

                outgoing.write(api::ExportProjectResponse {
                    name: file.name,
                    json,
                });
            }
            api::Request::ListEntities => {
                let Some(request) = incoming.read::<api::ListEntitiesRequest>() else {
                    return Ok(());
                };

                outgoing.write(
                    match shared.select_entities(request.entity.as_deref(), request.kind) {
                        Ok(entities) => api::ListEntitiesResponse {
                            entities,
                            error: None,
                        },
                        Err(error) => api::ListEntitiesResponse {
                            entities: Vec::new(),
                            error: Some(error.to_string()),
                        },
                    },
                );
            }
            api::Request::ReadParam => {
                let Some(request) = incoming.read::<api::ReadParamRequest>() else {
                    return Ok(());
                };

                outgoing.write(param_response(shared.read_param(&request.address)));
            }
            api::Request::WriteParam => {
                let Some(request) = incoming.read::<api::WriteParamRequest>() else {
                    return Ok(());
                };

                outgoing.write(param_response(
                    shared.write_param(&request.address, &request.change),
                ));
            }
            api::Request::ImportProject => {
                let Some(request) = incoming.read::<api::ImportProjectRequest>() else {
                    return Ok(());
                };

                let response = match crate::shared::ProjectFile::from_json(&request.json) {
                    Ok(file) => api::ImportProjectResponse {
                        project_id: shared.import_project(&file, &request.name, project_now()),
                        refusal: None,
                    },
                    Err(refusal) => {
                        tracing::info!(?refusal, "Refused a project file");
                        api::ImportProjectResponse {
                            project_id: api::ProjectId::default(),
                            refusal: Some(refusal),
                        }
                    }
                };

                outgoing.write(response);
            }
            api::Request::CreateProjectFolder => {
                let Some(request) = incoming.read::<api::CreateProjectFolderRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectFolderResponse::from(
                    shared.create_project_folder(&request.folder),
                ));
            }
            api::Request::RenameProjectFolder => {
                let Some(request) = incoming.read::<api::RenameProjectFolderRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectFolderResponse::from(
                    shared.rename_project_folder(&request.folder, &request.name),
                ));
            }
            api::Request::RemoveProjectFolder => {
                let Some(request) = incoming.read::<api::RemoveProjectFolderRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::ProjectFolderResponse::from(
                    shared.remove_project_folder(&request.folder),
                ));
            }
            api::Request::RevealRetiredTakes => {
                if incoming.read::<api::RevealRetiredTakesRequest>().is_none() {
                    return Ok(());
                }

                let directory = shared.tracks_directory();
                let response = if !directory.is_dir() {
                    api::RevealResponse {
                        revealed: false,
                        refusal: Some(api::RevealRefusal::MissingDirectory),
                    }
                } else {
                    match browser::reveal(&directory).await {
                        Ok(Ok(())) => api::RevealResponse {
                            revealed: true,
                            refusal: None,
                        },
                        Ok(Err(error)) => {
                            tracing::warn!(?error, "Revealing retired takes folder");
                            api::RevealResponse {
                                revealed: false,
                                refusal: Some(api::RevealRefusal::LaunchFailed),
                            }
                        }
                        Err(error) => {
                            tracing::warn!(?error, "Revealing retired takes folder task");
                            api::RevealResponse {
                                revealed: false,
                                refusal: Some(api::RevealRefusal::LaunchFailed),
                            }
                        }
                    }
                };
                outgoing.write(response);
            }
            api::Request::SetRecordingConfig => {
                let Some(request) = incoming.read::<api::SetRecordingConfigRequest>() else {
                    return Ok(());
                };

                let field = api::ConfigField::from_key(&request.key);

                if matches!(
                    field,
                    Some(api::ConfigField::Name | api::ConfigField::Folder)
                ) {
                    let server = self.client.server();
                    let recording_id = request.recording_id;
                    let value = request.value.as_str().map(String::from).unwrap_or_default();
                    let renaming = field == Some(api::ConfigField::Name);

                    let placed = self
                        .client
                        .server()
                        .shared()
                        .library_work()
                        .run("place-recording", move || {
                            let state = server.shared();
                            let value = value.trim();

                            match renaming {
                                true => crate::tracks::library_files::place(
                                    &state,
                                    recording_id,
                                    None,
                                    Some(value),
                                ),
                                false => crate::tracks::library_files::place(
                                    &state,
                                    recording_id,
                                    Some(value),
                                    None,
                                ),
                            }
                        })
                        .await
                        .unwrap_or(Err(api::LibraryRefusal::Failed));

                    if renaming {
                        shared.add_recording_history(
                            recording_id,
                            api::RecordingHistoryAction::Renamed,
                            match placed {
                                Ok(_) => api::RecordingHistoryOutcome::Succeeded,
                                Err(_) => history_outcome(Some(api::ActionRefusal::Failed)),
                            },
                            None,
                        );
                    }

                    outgoing.write(match placed {
                        Ok(_) => api::SetRecordingConfigResponse {
                            changed: true,
                            refusal: None,
                            library: None,
                        },
                        Err(refusal) => api::SetRecordingConfigResponse {
                            changed: false,
                            refusal: Some(match refusal {
                                api::LibraryRefusal::Missing => api::ActionRefusal::Missing,
                                _ => api::ActionRefusal::Failed,
                            }),
                            library: Some(refusal),
                        },
                    });

                    return Ok(());
                }

                let changed =
                    shared.set_recording_config(request.recording_id, request.key, request.value);

                outgoing.write(api::SetRecordingConfigResponse {
                    changed,
                    refusal: if changed {
                        None
                    } else {
                        shared
                            .recording(request.recording_id)
                            .map(|_| api::ActionRefusal::Failed)
                            .or(Some(api::ActionRefusal::Missing))
                    },
                    library: None,
                });
            }
            api::Request::CreateLibraryFolder => {
                let Some(request) = incoming.read::<api::CreateLibraryFolderRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let folder = request.folder.trim().to_owned();

                let refusal = self
                    .client
                    .server()
                    .shared()
                    .library_work()
                    .run("create-library-folder", move || {
                        let shared = server.shared();
                        crate::tracks::library_files::create_folder(
                            &shared,
                            shared.open_project_id(),
                            &folder,
                        )
                    })
                    .await
                    .unwrap_or(Err(api::LibraryRefusal::Failed))
                    .err();

                outgoing.write(api::LibraryFolderResponse { refusal });
            }
            api::Request::RenameLibraryFolder => {
                let Some(request) = incoming.read::<api::RenameLibraryFolderRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let folder = request.folder.to_owned();
                let name = request.name.trim().to_owned();

                let refusal = self
                    .client
                    .server()
                    .shared()
                    .library_work()
                    .run("rename-library-folder", move || {
                        let shared = server.shared();
                        crate::tracks::library_files::rename_folder(
                            &shared,
                            shared.open_project_id(),
                            &folder,
                            &name,
                        )
                    })
                    .await
                    .unwrap_or(Err(api::LibraryRefusal::Failed))
                    .err();

                outgoing.write(api::LibraryFolderResponse { refusal });
            }
            api::Request::MoveLibraryFolder => {
                let Some(request) = incoming.read::<api::MoveLibraryFolderRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let folder = request.folder.to_owned();
                let into = request.into.to_owned();

                let refusal = self
                    .client
                    .server()
                    .shared()
                    .library_work()
                    .run("move-library-folder", move || {
                        let shared = server.shared();
                        crate::tracks::library_files::move_folder(
                            &shared,
                            shared.open_project_id(),
                            &folder,
                            &into,
                        )
                    })
                    .await
                    .unwrap_or(Err(api::LibraryRefusal::Failed))
                    .err();

                outgoing.write(api::LibraryFolderResponse { refusal });
            }
            api::Request::RemoveLibraryFolder => {
                let Some(request) = incoming.read::<api::RemoveLibraryFolderRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let peaks = self.peaks.clone();
                let origin = incoming.channel();
                let folder = request.folder.to_owned();
                let contents = request.contents;

                let refusal = tokio::spawn(async move {
                    remove_library_folder(&server.shared_from(origin), &peaks, &folder, contents)
                        .await
                })
                .await
                .unwrap_or(Some(api::LibraryRefusal::Failed));

                outgoing.write(api::LibraryFolderResponse { refusal });
            }
            api::Request::LibraryRecordings => {
                if incoming.read::<api::LibraryRecordingsRequest>().is_none() {
                    return Ok(());
                }

                outgoing.write(shared.open_library());
            }
            api::Request::ProjectRecordings => {
                let Some(request) = incoming.read::<api::ProjectRecordingsRequest>() else {
                    return Ok(());
                };

                outgoing.write(shared.library_of(request.project));
            }
            api::Request::ImportFromProject => {
                let Some(request) = incoming.read::<api::ImportFromProjectRequest>() else {
                    return Ok(());
                };

                let server = self.client.server();
                let origin = incoming.channel();
                let response = server
                    .shared()
                    .library_work()
                    .run("import-from-project", move || {
                        crate::tracks::library_files::import_from_project(
                            &server.shared_from(origin),
                            request.project,
                            request.recording_id,
                        )
                    })
                    .await
                    .map_or(
                        api::ImportFromProjectResponse {
                            recording_id: None,
                            refusal: Some(api::ImportFromProjectRefusal::Missing),
                        },
                        |result| match result {
                            Ok(recording_id) => api::ImportFromProjectResponse {
                                recording_id: Some(recording_id),
                                refusal: None,
                            },
                            Err(refusal) => api::ImportFromProjectResponse {
                                recording_id: None,
                                refusal: Some(refusal),
                            },
                        },
                    );

                outgoing.write(response);
            }
            api::Request::AddGraphLink => {
                let Some(request) = incoming.read::<api::AddGraphLinkRequest>() else {
                    return Ok(());
                };

                shared.add_graph_link_target(request.port, request.target, request.rule);
                outgoing.write(api::Empty);
            }
            api::Request::SetGraphLinkLayout => {
                let Some(request) = incoming.read::<api::SetGraphLinkLayoutRequest>() else {
                    return Ok(());
                };

                shared.set_graph_link_layout(request.id, request.layout);
                outgoing.write(api::Empty);
            }
            api::Request::RemapGraphLink => {
                let Some(request) = incoming.read::<api::RemapGraphLinkRequest>() else {
                    return Ok(());
                };

                shared.remap_graph_link(request.id, request.node, &request.toggle);
                outgoing.write(api::Empty);
            }
            api::Request::SetGraphLinkRule => {
                let Some(request) = incoming.read::<api::SetGraphLinkRuleRequest>() else {
                    return Ok(());
                };

                shared.set_graph_link_rule(request.id, request.rule);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveGraphLink => {
                let Some(request) = incoming.read::<api::RemoveGraphLinkRequest>() else {
                    return Ok(());
                };

                shared.remove_graph_link(request.id);
                outgoing.write(api::Empty);
            }
            api::Request::ReapplyGraphLink => {
                let Some(request) = incoming.read::<api::ReapplyGraphLinkRequest>() else {
                    return Ok(());
                };

                shared.reapply_graph_link(request.id);
                outgoing.write(api::Empty);
            }
            api::Request::SetGraphLinkEnabled => {
                let Some(request) = incoming.read::<api::SetGraphLinkEnabledRequest>() else {
                    return Ok(());
                };

                shared.set_graph_link_enabled(request.id, request.enabled);
                outgoing.write(api::Empty);
            }
            api::Request::SetGraphLinkExclusive => {
                let Some(request) = incoming.read::<api::SetGraphLinkExclusiveRequest>() else {
                    return Ok(());
                };

                shared.set_graph_link_exclusive(request.id, request.exclusive);
                outgoing.write(api::Empty);
            }
            api::Request::SetStripRecord => {
                let Some(request) = incoming.read::<api::SetStripRecordRequest>() else {
                    return Ok(());
                };

                shared.set_strip_record(request.target, request.record);
                outgoing.write(api::Empty);
            }
            api::Request::AddTrack => {
                let Some(request) = incoming.read::<api::AddTrackRequest>() else {
                    return Ok(());
                };

                shared.add_track(request.target, request.insertion);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackConfig => {
                let Some(request) = incoming.read::<api::SetTrackConfigRequest>() else {
                    return Ok(());
                };

                shared.set_track_config(request.track_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackTap => {
                let Some(request) = incoming.read::<api::SetTrackTapRequest>() else {
                    return Ok(());
                };

                apply_track_tap(&shared, request);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackFeed => {
                let Some(request) = incoming.read::<api::SetTrackFeedRequest>() else {
                    return Ok(());
                };

                apply_track_feed(&shared, request);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackFold => {
                let Some(request) = incoming.read::<api::SetTrackFoldRequest>() else {
                    return Ok(());
                };

                shared.set_track_fold(request.track_id, request.fold);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackCapture => {
                let Some(request) = incoming.read::<api::SetTrackCaptureRequest>() else {
                    return Ok(());
                };

                shared.set_track_capture(request.track_id, request.capture);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackArm => {
                let Some(request) = incoming.read::<api::SetTrackArmRequest>() else {
                    return Ok(());
                };

                shared.set_track_arm(request.track_id, request.armed);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackState => {
                let Some(request) = incoming.read::<api::SetTrackStateRequest>() else {
                    return Ok(());
                };

                shared.set_track_state(
                    request.track_id,
                    request.gain,
                    request.muted,
                    request.soloed,
                );
                outgoing.write(api::Empty);
            }
            api::Request::SetSnippetMute => {
                let Some(request) = incoming.read::<api::SetSnippetMuteRequest>() else {
                    return Ok(());
                };

                shared.set_snippet_mute(request.snippet_id, request.muted);
                outgoing.write(api::Empty);
            }
            api::Request::SetSnippetName => {
                let Some(request) = incoming.read::<api::SetSnippetNameRequest>() else {
                    return Ok(());
                };

                shared.set_snippet_name(request.snippet_id, &request.name);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveTrack => {
                let Some(request) = incoming.read::<api::RemoveTrackRequest>() else {
                    return Ok(());
                };

                let result = shared.remove_track_outcome(request.track_id);
                outgoing.write(api::TrackActionResponse {
                    applied: result.is_ok(),
                    refusal: result.err(),
                });
            }
            api::Request::ReorderTrack => {
                let Some(request) = incoming.read::<api::ReorderTrackRequest>() else {
                    return Ok(());
                };

                shared.reorder_track(request.track_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::MoveSnippet => {
                let Some(request) = incoming.read::<api::MoveSnippetRequest>() else {
                    return Ok(());
                };

                shared.move_snippet(request.snippet_id, request.at, request.track_id);
                outgoing.write(api::Empty);
            }
            api::Request::MoveSnippets => {
                let Some(request) = incoming.read::<api::MoveSnippetsRequest>() else {
                    return Ok(());
                };
                shared.move_snippets(&request.snippets, request.restack.as_ref());
                outgoing.write(api::Empty);
            }
            api::Request::CopySnippets => {
                let Some(request) = incoming.read::<api::CopySnippetsRequest>() else {
                    return Ok(());
                };
                shared.copy_snippets(&request.snippets);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveSnippets => {
                let Some(request) = incoming.read::<api::RemoveSnippetsRequest>() else {
                    return Ok(());
                };
                let (applied, refusals) = shared.remove_snippets_outcome(&request.snippets);
                outgoing.write(api::TrackBatchResponse {
                    applied,
                    refused: refusals.len() as u32,
                    refusals,
                });
            }
            api::Request::EditNotesBatch => {
                let Some(request) = incoming.read::<api::EditNotesBatchRequest>() else {
                    return Ok(());
                };
                outgoing.write(api::EditNotesBatchResponse {
                    taken: shared.edit_notes_batch(&request.edits).await,
                });
            }
            api::Request::CutSnippet => {
                let Some(request) = incoming.read::<api::CutSnippetRequest>() else {
                    return Ok(());
                };

                let result = shared.cut_snippet_outcome(request.snippet_id, request.at);
                outgoing.write(api::TrackActionResponse {
                    applied: result.is_ok(),
                    refusal: result.err(),
                });
            }
            api::Request::JoinSnippets => {
                let Some(request) = incoming.read::<api::JoinSnippetsRequest>() else {
                    return Ok(());
                };

                let (applied, refusals) = shared.join_run_outcome(&request.snippets, request.shape);
                outgoing.write(api::TrackBatchResponse {
                    applied,
                    refused: refusals.len() as u32,
                    refusals,
                });
            }
            api::Request::PartSnippet => {
                let Some(request) = incoming.read::<api::PartSnippetRequest>() else {
                    return Ok(());
                };

                shared.part_snippet(request.snippet_id);
                outgoing.write(api::Empty);
            }
            api::Request::ShapeSnippet => {
                let Some(request) = incoming.read::<api::ShapeSnippetRequest>() else {
                    return Ok(());
                };

                shared.shape_snippet(
                    request.snippet_id,
                    request.part as usize,
                    request.shape,
                    request.fade,
                );
                outgoing.write(api::Empty);
            }
            api::Request::FadeSnippet => {
                let Some(request) = incoming.read::<api::FadeSnippetRequest>() else {
                    return Ok(());
                };

                shared.fade_snippet(
                    request.snippet_id,
                    request.part as usize,
                    request.tail,
                    request.frames,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SlidePart => {
                let Some(request) = incoming.read::<api::SlidePartRequest>() else {
                    return Ok(());
                };

                shared.slide_part(request.snippet_id, request.part as usize, request.start);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveSnippet => {
                let Some(request) = incoming.read::<api::RemoveSnippetRequest>() else {
                    return Ok(());
                };

                let result = shared.remove_snippet_outcome(request.snippet_id);
                outgoing.write(api::TrackActionResponse {
                    applied: result.is_ok(),
                    refusal: result.err(),
                });
            }
            api::Request::SetTransport => {
                let Some(request) = incoming.read::<api::SetTransportRequest>() else {
                    return Ok(());
                };

                shared.set_transport(request.command);
                outgoing.write(api::Empty);
            }
            api::Request::LoadTakePlayer => {
                let Some(request) = incoming.read::<api::LoadTakePlayerRequest>() else {
                    return Ok(());
                };
                let result = load_take_player(&shared, &request).await;
                let mut response = shared.take_player(request.target);
                if let Err(error) = result {
                    response.error = Some(take_player_error(&error));
                }
                outgoing.write(response);
            }
            api::Request::TakePlayer => {
                let Some(request) = incoming.read::<api::TakePlayerRequest>() else {
                    return Ok(());
                };
                outgoing.write(shared.take_player(request.target));
            }
            api::Request::ControlTakePlayer => {
                let Some(request) = incoming.read::<api::ControlTakePlayerRequest>() else {
                    return Ok(());
                };
                let result =
                    shared.control_take_player(request.target, request.command, request.revision);
                let mut response = shared.take_player(request.target);
                if let Err(error) = result {
                    response.error = Some(take_player_error(&error));
                }
                outgoing.write(response);
            }
            api::Request::MoveTakePlayer => {
                let Some(request) = incoming.read::<api::MoveTakePlayerRequest>() else {
                    return Ok(());
                };
                let result = shared.move_take_player(request.from, request.to, request.revision);
                let mut response = shared.take_player(request.to);
                if let Err(error) = result {
                    response.error = Some(take_player_error(&error));
                }
                outgoing.write(response);
            }
            api::Request::ResizeSnippet => {
                let Some(request) = incoming.read::<api::ResizeSnippetRequest>() else {
                    return Ok(());
                };

                shared.resize_snippet(
                    request.snippet_id,
                    request.at,
                    request.lead,
                    request.offset,
                    request.len,
                );
                outgoing.write(api::Empty);
            }
            api::Request::Undo => {
                let Some(request) = incoming.read::<api::UndoRequest>() else {
                    return Ok(());
                };

                let result = if request.redo {
                    shared.redo_result().await
                } else {
                    shared.undo_result().await
                };

                outgoing.write(api::UndoResponse {
                    applied: result.applied,
                    partial: result.partial,
                });
            }
            api::Request::CopySnippet => {
                let Some(request) = incoming.read::<api::CopySnippetRequest>() else {
                    return Ok(());
                };

                shared.copy_snippet(request.snippet_id, request.at, request.track_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderSnippet => {
                let Some(request) = incoming.read::<api::ReorderSnippetRequest>() else {
                    return Ok(());
                };

                shared.reorder_snippet(request.snippet_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::SnippetPeaks => {
                let Some(request) = incoming.read::<api::SnippetPeaksRequest>() else {
                    return Ok(());
                };

                outgoing.write(
                    request_snippet_peaks(&self.client.server(), &self.peaks, &request).await,
                );
            }
            api::Request::SnippetNotes => {
                let Some(request) = incoming.read::<api::SnippetNotesRequest>() else {
                    return Ok(());
                };

                outgoing.write(snippet_notes(&shared, &request).await);
            }
            api::Request::EditNotes => {
                let Some(request) = incoming.read::<api::EditNotesRequest>() else {
                    return Ok(());
                };

                outgoing.write(edit_notes(&shared, &request).await);
            }
            api::Request::RecordingHistory => {
                let Some(request) = incoming.read::<api::RecordingHistoryRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::RecordingHistoryResponse {
                    entries: shared
                        .recording_history(request.recording_id)
                        .unwrap_or_default(),
                });
            }
            api::Request::DrawTake => {
                let Some(request) = incoming.read::<api::DrawTakeRequest>() else {
                    return Ok(());
                };

                outgoing.write(draw_take(&shared, &request).await);
            }
            api::Request::PlaceLibraryTake => {
                let Some(request) = incoming.read::<api::PlaceLibraryTakeRequest>() else {
                    return Ok(());
                };

                outgoing.write(api::PlaceLibraryTakeResponse {
                    taken: shared
                        .place_library_recording(request.recording_id, request.track_id, request.at)
                        .is_some(),
                });
            }
            api::Request::Unknown(_) => {}
        }

        Ok(())
    }
}

fn restored_history_target(
    restored: Result<api::RecordingId>,
    old_id: Option<api::RecordingId>,
    refusal: impl FnOnce(anyhow::Error) -> api::ActionRefusal,
) -> (Option<api::RecordingId>, Option<api::ActionRefusal>) {
    match restored {
        Ok(id) => (Some(id), None),
        Err(error) => (old_id, Some(refusal(error))),
    }
}

/// **One gesture's worth of notes out of a take and into it**, and whether the
/// desk took it.
///
/// The answer is written down rather than dropped: a take still being written,
/// a part that is not there and a file that would not read are all refusals
/// that change nothing, and an editor told only that the request arrived cannot
/// tell one from a change it can read back.
async fn edit_notes(
    shared: &crate::shared::SharedState<'_>,
    request: &api::EditNotesRequest,
) -> api::EditNotesResponse {
    let taken = shared
        .edit_notes(
            request.snippet_id,
            request.part as usize,
            &request.remove,
            &request.add,
        )
        .await;

    api::EditNotesResponse { taken }
}

/// **The rate a drawn take counts its frames in** where the graph has not said
/// what it is running at. It is the same fallback the window itself works its
/// timeline in, so a stretch dragged out before a graph exists is as long as
/// the pointer said it was.
const DRAWN_RATE: u32 = 48_000;

/// **A MIDI take with nothing in it, dragged out on a lane.**
///
/// The file goes down before any row names it, the way an import does: a
/// recording pointing at a `.lmid` that is not there is a take the roll can
/// never read and never write, where a file nothing names is only a stray file
/// in the takes folder.
async fn draw_take(
    shared: &crate::shared::SharedState<'_>,
    request: &api::DrawTakeRequest,
) -> api::DrawTakeResponse {
    if request.len == 0
        || request.notes.iter().any(|note| {
            note.at >= request.len
                || note.end() > request.len
                || note.len == 0
                || note.note > 127
                || note.channel > 15
                || !(1..=127).contains(&note.velocity)
        })
    {
        return api::DrawTakeResponse { taken: false };
    }

    let files = shared.track_files();

    if files.is_unset() {
        return api::DrawTakeResponse { taken: false };
    }

    let rate = match shared.graph_rate() {
        0 => DRAWN_RATE,
        rate => rate,
    };

    let recording_id = api::RecordingId::random();
    let started = crate::tracks::file::now_millis();
    let path = files.directory().join(crate::tracks::recording_file(
        recording_id,
        api::Signal::Midi,
    ));
    let storage = files.storage.clone();

    let notes = request.notes.clone();
    let len = request.len;
    let written = blocking::spawn("draw-take", move || {
        crate::tracks::midi::create(&*storage, &path, rate)?.finalize()?;
        if !notes.is_empty() {
            let take = crate::tracks::midi::open(&*storage, &path)?;
            let (bytes, _) = take.edited(len, &[], &notes);
            storage.write(&path, &bytes)?;
        }
        anyhow::Ok(())
    })
    .await;

    match written {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(?error, "Could not draw a take");
            return api::DrawTakeResponse { taken: false };
        }
        Err(error) => {
            tracing::error!(?error, "Could not draw a take");
            return api::DrawTakeResponse { taken: false };
        }
    }

    let taken = shared
        .draw_take(
            recording_id,
            request.track_id,
            request.at,
            request.len,
            rate,
            started,
        )
        .is_some();

    api::DrawTakeResponse { taken }
}

/// One take's waveform window, preferring whatever a rebuild in progress has
/// recomputed so far and falling back to the stored summary for the rest of
/// it -- see [`crate::tracks::peaks::Cache::rebuilding_window`].
async fn take_window(
    cache: &crate::tracks::peaks::Cache,
    files: &crate::tracks::Files,
    placement: &crate::shared::Placement,
    want: u32,
    from: usize,
    to: usize,
) -> Option<crate::tracks::peaks::Window> {
    if let Some(window) = cache
        .rebuilding_window(files, placement, want, from, to)
        .await
    {
        return Some(window);
    }

    cache.window(files, placement, want, from, to).await
}

/// Return no-data promptly and let the server-owned operation publish progress.
async fn request_snippet_peaks(
    server: &Shared,
    cache: &Arc<crate::tracks::peaks::Cache>,
    request: &api::SnippetPeaksRequest,
) -> api::SnippetPeaksResponse {
    let shared = server.shared();
    let response = snippet_peaks(&shared, cache, request).await;
    if response.answered || recording_is_live(&shared, request.recording_id) {
        return response;
    }
    let Some(recording) = shared.recording(request.recording_id) else {
        return response;
    };
    if recording.removed || recording.signal != api::Signal::Audio || recording.file.is_empty() {
        return response;
    }
    let files = shared.track_files();
    if files.is_unset() || files.peaks_path(recording.id).is_none() {
        return response;
    }
    let after = recording.history.first().map_or(0, |entry| entry.at);
    let Some(operation) = cache.begin_automatic(&files, recording.id, after) else {
        return response;
    };
    let server = server.clone();
    let cache = cache.clone();
    tokio::spawn(async move {
        let _working = server.shared().library_work().lock().await;
        let shared = server.shared();
        let current = shared.recording(recording.id);
        let mut attempted = false;
        let refusal = if recording_is_live(&shared, recording.id) {
            Some(api::ActionRefusal::Recording)
        } else {
            match current {
                None => Some(api::ActionRefusal::Missing),
                Some(recording) if recording.removed => Some(api::ActionRefusal::Removed),
                Some(recording) => {
                    let files = shared.track_files();
                    attempted = true;
                    match cache
                        .rebuild(
                            files,
                            recording.id,
                            recording.file,
                            recording.format,
                            operation.reporter(),
                        )
                        .await
                    {
                        Ok(true) => None,
                        Ok(false) => Some(api::ActionRefusal::Busy),
                        Err(error) => {
                            tracing::warn!(?error, recording_id = ?recording.id, "Automatically rebuilding a waveform");
                            Some(if crate::tracks::file::is_missing(&error) {
                                api::ActionRefusal::Missing
                            } else {
                                api::ActionRefusal::Failed
                            })
                        }
                    }
                }
            }
        };
        if !attempted || refusal == Some(api::ActionRefusal::Busy) {
            cache.allow_automatic(recording.id);
        }
        finish_recording_operation(&shared, operation, history_outcome(refusal), None);
    });
    response
}

/// **One take's waveform, over the stretch the lane asked about.**
///
/// The Library's Player has no take in hand for a bare recording, so it asks
/// with [`api::SnippetId::EMPTY`] and `request.recording_id` alone. Resolved
/// here to the recording's own still-writing snippet, if it has one, before
/// the placement lookup below -- otherwise that ask would miss
/// [`crate::shared::SharedState::snippet_placement`] and fall to the disk
/// branch meant for a finished recording, reading a stale file the writer has
/// not caught up to yet and, once, building a `.peaks` summary for audio that
/// has not finished being recorded.
async fn snippet_peaks(
    shared: &crate::shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    request: &api::SnippetPeaksRequest,
) -> api::SnippetPeaksResponse {
    let from = request.from as usize;
    let mut first = request.from;

    let to = match request.to {
        0 => usize::MAX,
        to => to as usize,
    };

    let want = request.bucket;

    let snippet_id = if request.snippet_id == api::SnippetId::EMPTY {
        shared
            .active_recording_snippet(request.recording_id)
            .unwrap_or(request.snippet_id)
    } else {
        request.snippet_id
    };

    let answer = match shared.snippet_placement(snippet_id, request.part as usize) {
        Some(placement) if placement.recording => shared
            .live_peaks(snippet_id, want, from, to)
            .map(|(bucket, channels, start, min, max)| {
                first = start as u32;
                let origin = start as u64 * u64::from(bucket.max(1));
                (bucket, channels, origin, min, max)
            }),
        Some(placement) => {
            let files = shared.track_files();

            let placement = crate::shared::Placement {
                offset: request.offset,
                len: request.len,
                ..placement
            };

            take_window(cache, &files, &placement, want, from, to)
                .await
                .map(|window| {
                    (
                        window.bucket,
                        window.channels,
                        window.origin,
                        window.min,
                        window.max,
                    )
                })
        }
        None => match shared.recording_placement(request.recording_id, request.offset, request.len)
        {
            None => None,
            Some(placement) => {
                let files = shared.track_files();

                take_window(cache, &files, &placement, want, from, to)
                    .await
                    .map(|window| {
                        (
                            window.bucket,
                            window.channels,
                            window.origin,
                            window.min,
                            window.max,
                        )
                    })
            }
        },
    };

    let answered = answer.is_some();

    let (bucket, channels, origin, min, max) = answer.unwrap_or_else(|| {
        use crate::tracks::file::{PEAK_BUCKET, level_for};

        let bucket = PEAK_BUCKET
            .checked_shl(level_for(PEAK_BUCKET, want) as u32)
            .unwrap_or(u32::MAX);

        (bucket, 0, 0, Vec::new(), Vec::new())
    });

    api::SnippetPeaksResponse {
        bucket,
        channels,
        first,
        origin,
        min,
        max,
        answered,
    }
}

/// **One take's notes, over the stretch the piano roll asked about.**
///
/// There is no cache under this the way `peaks::Cache` sits under a waveform,
/// and there should not be. A waveform summary is megabytes and is read every
/// time the view moves; a whole minute of MIDI is a few kilobytes and is read
/// once per take. Going to the file each time is what makes a take somebody has
/// just edited, and a take that is still being recorded, answer with what is
/// actually on the disk rather than with what was there when it was last read.
async fn snippet_notes(
    shared: &crate::shared::SharedState<'_>,
    request: &api::SnippetNotesRequest,
) -> api::SnippetNotesResponse {
    let unread = || api::SnippetNotesResponse {
        notes: Vec::new(),
        answered: false,
    };

    let placement = shared
        .snippet_placement(request.snippet_id, request.part as usize)
        .map(|placement| crate::shared::Placement {
            offset: request.offset,
            len: request.len,
            ..placement
        })
        .or_else(|| shared.recording_placement(request.recording_id, request.offset, request.len));

    let Some(placement) = placement else {
        return unread();
    };

    let files = shared.track_files();

    if files.is_unset() || placement.file.is_empty() {
        return unread();
    }

    let path = files.directory().join(&placement.file);
    let storage = files.storage.clone();

    let read = blocking::spawn("track-notes", move || {
        crate::tracks::midi::open(&*storage, &path)
    })
    .await;

    let Ok(Ok(take)) = read else {
        return unread();
    };

    let end = take
        .end()
        .max(placement.offset.saturating_add(placement.len));

    let to = match request.to {
        0 => u64::MAX,
        to => to,
    };

    let notes = take
        .notes(end)
        .into_iter()
        .filter(|note| note.at < to && note.end() > request.from)
        .collect();

    api::SnippetNotesResponse {
        notes,
        answered: true,
    }
}

fn reveal_take_target(
    recording_exists: bool,
    directory: Option<std::path::PathBuf>,
) -> Result<std::path::PathBuf, api::RevealRefusal> {
    if !recording_exists {
        return Err(api::RevealRefusal::MissingRecording);
    }
    let Some(directory) = directory else {
        return Err(api::RevealRefusal::MissingDirectory);
    };
    directory
        .is_dir()
        .then_some(directory)
        .ok_or(api::RevealRefusal::MissingDirectory)
}

/// Whether any snippet on the desk is still writing `recording_id`. Shared by
/// every request that only makes sense once a take is finished -- a rebuild,
/// a check, or a repair all refuse while this is true, since a take being
/// written already draws its waveform live from the writer
/// (`SharedState::live_peaks`) and has nothing finished on disk yet to read.
fn recording_is_live(shared: &shared::SharedState<'_>, recording_id: api::RecordingId) -> bool {
    shared
        .tracks()
        .lock()
        .values()
        .flat_map(|track| track.snippets.values())
        .any(|snippet| snippet.recording && snippet.recording_id() == recording_id)
}

/// **Whether `recording`'s file is already known to be gone**, checked
/// cheaply -- existence only, never a read -- so a lane can mark a take
/// before anyone tries to play, rebuild, or check it. `None` while the
/// recording is still being written, since its file is naturally not there
/// yet or still growing, and that is not what this reports; also `None` for
/// MIDI, which names no WAV to be missing, and while no directory is set at
/// all. A deeper problem (the file is there but will not open, say) is still
/// only ever found by actually trying a rebuild, check, or repair.
///
/// Checked first and apart from the rest: a recording taken out of the
/// library on purpose (`remove_recording`) always names
/// [`api::ActionRefusal::Removed`], never [`api::ActionRefusal::Missing`],
/// whatever its signal or its file's own state -- the fix is to restore it
/// from the retired list, not to put a file back in the takes folder.
pub(crate) fn recording_file_problem(
    shared: &shared::SharedState<'_>,
    recording: &shared::Recording,
) -> Option<api::ActionRefusal> {
    if recording.removed {
        return Some(api::ActionRefusal::Removed);
    }

    if recording.signal.is_midi() || recording_is_live(shared, recording.id) {
        return None;
    }

    let files = shared.track_files();

    if files.is_unset()
        || files
            .storage()
            .exists(&files.directory().join(&recording.file))
    {
        None
    } else {
        Some(api::ActionRefusal::Missing)
    }
}

/// **Recompute one take's waveform from its audio, on request.**
///
/// Refused while any snippet is still writing this recording; see
/// [`recording_is_live`]. Every other take is safe to reread unconditionally
/// -- `wav::Reader` (in place of `hound` since df2d95ff) recovers a
/// plain-RIFF file's true length itself whenever its header undercounts, so a
/// rebuild here always sees the whole file rather than whatever a wrapped
/// 32-bit header claims.
async fn rebuild_peaks(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    recording_id: api::RecordingId,
) -> api::RebuildPeaksResponse {
    fn refused(reason: api::ActionRefusal) -> api::RebuildPeaksResponse {
        api::RebuildPeaksResponse {
            operation_id: None,
            rebuilt: false,
            refusal: Some(reason),
        }
    }

    if recording_is_live(shared, recording_id) {
        return refused(api::ActionRefusal::Recording);
    }

    let Some(recording) = shared.recording(recording_id) else {
        return refused(api::ActionRefusal::Missing);
    };

    if recording.removed {
        return refused(api::ActionRefusal::Removed);
    }

    let files = shared.track_files();

    let Some(operation) = begin_recording_operation(
        shared,
        cache,
        recording_id,
        api::RecordingHistoryAction::Rebuilt,
    ) else {
        return refused(api::ActionRefusal::Busy);
    };

    let mut response = match cache
        .rebuild(
            files.clone(),
            recording_id,
            recording.file,
            recording.format,
            operation.reporter(),
        )
        .await
    {
        Ok(true) => api::RebuildPeaksResponse {
            operation_id: None,
            rebuilt: true,
            refusal: None,
        },
        Ok(false) => refused(api::ActionRefusal::Busy),
        Err(error) => {
            tracing::warn!(?error, ?recording_id, "Rebuilding a waveform");

            if crate::tracks::file::is_missing(&error) {
                refused(api::ActionRefusal::Missing)
            } else {
                refused(api::ActionRefusal::Failed)
            }
        }
    };
    response.operation_id = Some(operation.id());
    finish_recording_operation(shared, operation, history_outcome(response.refusal), None);
    response
}

/// The wire's own telling of one [`crate::tracks::wav::ChunkKind`].
fn chunk_kind_to_api(kind: crate::tracks::wav::ChunkKind) -> api::ChunkKind {
    use crate::tracks::wav::ChunkKind as K;

    match kind {
        K::Info => api::ChunkKind::Info,
        K::Broadcast => api::ChunkKind::Broadcast,
        K::Cue => api::ChunkKind::Cue,
        K::Sampler => api::ChunkKind::Sampler,
        K::Fact => api::ChunkKind::Fact,
        K::Id3 => api::ChunkKind::Id3,
        K::Other => api::ChunkKind::Other,
    }
}

/// The wire's own telling of one [`crate::tracks::wav::LossItem`].
fn loss_item_to_api(item: crate::tracks::wav::LossItem) -> api::RepairLossItem {
    use crate::tracks::wav::LossItem as L;

    match item {
        L::Chunk { id, kind, bytes } => api::RepairLossItem::Chunk {
            id: String::from_utf8_lossy(&id).trim().to_string(),
            kind: chunk_kind_to_api(kind),
            bytes,
        },
        L::UnrecognizedTrailingBytes { bytes } => {
            api::RepairLossItem::UnrecognizedTrailingBytes { bytes }
        }
        L::ChannelMask { mask } => api::RepairLossItem::ChannelMask { mask },
    }
}

/// The wire's own telling of one [`crate::tracks::file::FileIssue`].
fn issue_to_api(issue: crate::tracks::file::FileIssue) -> api::FileIssue {
    use crate::tracks::file::FileIssue as F;

    match issue {
        F::HeaderLength {
            declared_frames,
            actual_frames,
        } => api::FileIssue::HeaderLength {
            declared_frames,
            actual_frames,
        },
        F::FrameCount {
            recorded_frames,
            actual_frames,
        } => api::FileIssue::FrameCount {
            recorded_frames,
            actual_frames,
        },
        F::Peaks => api::FileIssue::Peaks,
        F::UnsupportedForRewrite { loss, token } => api::FileIssue::UnsupportedForRewrite {
            discarded_bytes: loss.discarded_bytes(),
            items: loss.items.into_iter().map(loss_item_to_api).collect(),
            token,
        },
    }
}

/// **Check one recording's file for problems that would shorten its
/// waveform, or corrupt playback outside livemix, on request.**
///
/// Refused while any snippet is still writing this recording; see
/// [`recording_is_live`]. A MIDI recording names no WAV to check, so it
/// answers `checked: true` with nothing wrong and nothing to repair, rather
/// than trying to open one and failing.
async fn check_recording(
    shared: &shared::SharedState<'_>,
    recording_id: api::RecordingId,
) -> api::CheckRecordingResponse {
    fn refused(reason: api::ActionRefusal) -> api::CheckRecordingResponse {
        api::CheckRecordingResponse {
            operation_id: None,
            checked: false,
            refusal: Some(reason),
            issues: Vec::new(),
            needs_rewrite: false,
            repairable: false,
        }
    }

    if recording_is_live(shared, recording_id) {
        return refused(api::ActionRefusal::Recording);
    }

    let Some(recording) = shared.recording(recording_id) else {
        return refused(api::ActionRefusal::Missing);
    };

    if recording.removed {
        return refused(api::ActionRefusal::Removed);
    }

    if recording.signal.is_midi() {
        return api::CheckRecordingResponse {
            operation_id: None,
            checked: true,
            refusal: None,
            issues: Vec::new(),
            needs_rewrite: false,
            repairable: false,
        };
    }

    let files = shared.track_files();
    let file = recording.file;
    let frames = recording.frames;

    let checked = blocking::spawn("track-check", move || {
        crate::tracks::file::check(
            files.storage(),
            &files.directory().join(&file),
            files.peaks_path(recording_id).as_deref(),
            frames,
        )
    })
    .await;

    match checked {
        Ok(Ok(check)) => api::CheckRecordingResponse {
            operation_id: None,
            checked: true,
            refusal: None,
            needs_rewrite: check.needs_rewrite(),
            repairable: check.repairable(),
            issues: check.issues.into_iter().map(issue_to_api).collect(),
        },
        Ok(Err(error)) => {
            tracing::warn!(?error, ?recording_id, "Checking a recording's file");

            if crate::tracks::file::is_missing(&error) {
                refused(api::ActionRefusal::Missing)
            } else {
                refused(api::ActionRefusal::Unreadable)
            }
        }
        Err(error) => {
            tracing::warn!(?error, ?recording_id, "Checking a recording's file");
            refused(api::ActionRefusal::Failed)
        }
    }
}

/// **Fix whatever a check finds wrong with one recording's file, on
/// request.**
///
/// Refused while any snippet is still writing this recording; see
/// [`recording_is_live`]. Checks again right before doing anything -- another
/// request may already have fixed this file since the caller's own check --
/// and then does at most two things, reported separately: rewrites the audio
/// file itself, and rebuilds the waveform -- through
/// [`Cache::rebuild`](crate::tracks::peaks::Cache::rebuild), the same
/// progressive path an ordinary rebuild does -- whenever the file was just
/// rewritten or [`api::FileIssue::Peaks`] was found on its own. A
/// [`api::FileIssue::FrameCount`] found on its own is fixed by storing the
/// file's own count back, never by touching the file or rebuilding anything.
///
/// The rewrite itself happens two ways. Ordinarily, only for a
/// [`api::FileIssue::HeaderLength`] that is not also marked
/// [`api::FileIssue::UnsupportedForRewrite`] -- the destructive half, guarded
/// against a second repair of the same file by
/// [`Cache::repair`](crate::tracks::peaks::Cache::repair). When it *is* also
/// marked, an ordinary repair leaves the file untouched -- unless
/// `accept_loss` names the exact [`api::FileIssue::UnsupportedForRewrite::token`]
/// this fresh check just computed, in which case the explicit, loss-
/// accepting rewrite runs instead and [`Cache::repair`] revalidates that same
/// token again, immediately before replacing the file. A token that does not
/// match -- an older preview, or one for a file that changed since -- is
/// refused with [`api::ActionRefusal::Stale`] rather than silently falling
/// back to no rewrite at all, which would look like nothing was wrong with
/// what the caller thought they accepted.
#[cfg(test)]
async fn repair_recording(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    recording_id: api::RecordingId,
) -> api::RepairRecordingResponse {
    repair_recording_with_progress(shared, cache, recording_id, None, |_, _| {}).await
}

async fn repair_recording_with_progress(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    recording_id: api::RecordingId,
    accept_loss: Option<u64>,
    progress: impl FnMut(u64, u64) + Send + 'static,
) -> api::RepairRecordingResponse {
    fn refused(reason: api::ActionRefusal) -> api::RepairRecordingResponse {
        api::RepairRecordingResponse {
            operation_id: None,
            file: api::FileOutcome::Refused(reason),
            waveform: api::WaveformOutcome::Refused(reason),
            accepted_loss_bytes: None,
        }
    }

    if recording_is_live(shared, recording_id) {
        return refused(api::ActionRefusal::Recording);
    }

    let Some(recording) = shared.recording(recording_id) else {
        return refused(api::ActionRefusal::Missing);
    };

    if recording.removed {
        return refused(api::ActionRefusal::Removed);
    }

    if recording.signal.is_midi() {
        return api::RepairRecordingResponse {
            operation_id: None,
            file: api::FileOutcome::Unchanged,
            waveform: api::WaveformOutcome::Unchanged,
            accepted_loss_bytes: None,
        };
    }

    let files = shared.track_files();
    let mut file = recording.file;
    let frames = recording.frames;

    let checked = {
        let files = files.clone();
        let file = file.clone();

        blocking::spawn("track-check", move || {
            crate::tracks::file::check(
                files.storage(),
                &files.directory().join(&file),
                files.peaks_path(recording_id).as_deref(),
                frames,
            )
        })
        .await
    };

    let check = match checked {
        Ok(Ok(check)) => check,
        Ok(Err(error)) => {
            tracing::warn!(
                ?error,
                ?recording_id,
                "Checking a recording's file before repairing it"
            );

            return if crate::tracks::file::is_missing(&error) {
                refused(api::ActionRefusal::Missing)
            } else {
                refused(api::ActionRefusal::Unreadable)
            };
        }
        Err(error) => {
            tracing::warn!(
                ?error,
                ?recording_id,
                "Checking a recording's file before repairing it"
            );
            return refused(api::ActionRefusal::Unreadable);
        }
    };

    let mut file_outcome = api::FileOutcome::Unchanged;
    let mut accepted_loss_bytes = None;
    let rebuild_needed;

    // The loss-accepting rewrite is reachable only when an ordinary repair
    // is blocked by exactly the loss this fresh check just previewed, and
    // the caller named that same preview's own token back.
    let loss_rewrite = check
        .loss_preview()
        .filter(|(_, token)| accept_loss == Some(*token))
        .map(|(loss, token)| (loss.discarded_bytes(), token));

    if check.needs_rewrite() || loss_rewrite.is_some() {
        let repair_token = loss_rewrite.map(|(_, token)| token);

        // A file another recording also names is copied first, so the
        // rewrite reaches only this one.
        file = match shared.own_file(recording_id).await {
            Ok(file) => file,
            Err(error) => {
                tracing::warn!(
                    ?error,
                    ?recording_id,
                    "Giving a recording a file of its own"
                );
                return refused(api::ActionRefusal::Failed);
            }
        };

        match cache
            .repair(
                files.storage.clone(),
                files.directory().to_owned(),
                recording_id,
                file.clone(),
                repair_token,
            )
            .await
        {
            Ok(Some(real_frames)) => {
                shared.set_recording_frames(recording_id, real_frames);
                file_outcome = api::FileOutcome::Rewritten;
                accepted_loss_bytes = loss_rewrite.map(|(bytes, _)| bytes);
                rebuild_needed = true;
            }
            Ok(None) => return refused(api::ActionRefusal::Busy),
            Err(error) => {
                tracing::warn!(?error, ?recording_id, "Repairing a recording's file");

                return if crate::tracks::file::is_stale_loss_preview(&error) {
                    refused(api::ActionRefusal::Stale)
                } else {
                    refused(api::ActionRefusal::Failed)
                };
            }
        }
    } else {
        use crate::tracks::file::FileIssue;

        if accept_loss.is_some() && check.loss_preview().is_some() {
            // A token was named, but it does not match this file's current
            // preview -- refuse outright rather than quietly falling back to
            // the safe half only, which would look like nothing was wrong
            // with what the caller thought they accepted.
            return refused(api::ActionRefusal::Stale);
        }

        if let Some(actual_frames) = check.issues.iter().find_map(|issue| match issue {
            FileIssue::FrameCount { actual_frames, .. } => Some(*actual_frames),
            _ => None,
        }) {
            shared.set_recording_frames(recording_id, actual_frames);
        }

        rebuild_needed = check
            .issues
            .iter()
            .any(|issue| matches!(issue, FileIssue::Peaks));
    }

    let waveform_outcome = if rebuild_needed {
        match cache
            .rebuild(
                files.clone(),
                recording_id,
                file,
                recording.format,
                progress,
            )
            .await
        {
            Ok(true) => api::WaveformOutcome::Rebuilt,
            Ok(false) => api::WaveformOutcome::Refused(api::ActionRefusal::Busy),
            Err(error) => {
                tracing::warn!(
                    ?error,
                    ?recording_id,
                    "Rebuilding a waveform after a repair"
                );

                if crate::tracks::file::is_missing(&error) {
                    api::WaveformOutcome::Refused(api::ActionRefusal::Missing)
                } else {
                    api::WaveformOutcome::Refused(api::ActionRefusal::Failed)
                }
            }
        }
    } else {
        api::WaveformOutcome::Unchanged
    };

    api::RepairRecordingResponse {
        operation_id: None,
        file: file_outcome,
        waveform: waveform_outcome,
        accepted_loss_bytes,
    }
}

/// **Remove one recording from the library, on request.** The browser is the
/// one that warns when [`api::LibraryRecording::uses`] is not empty, from
/// that same field, before this is ever sent -- a take still naming this
/// recording is left exactly where it is, on whatever lane it was on. Its
/// row is marked [`removed`](shared::Recording::removed) rather than deleted
/// -- `file` and everything else about it are left exactly as they were, so
/// that take still resolves an id and a file name, but plays nothing while
/// the mark stands.
///
/// Refused while any snippet is still writing this recording; see
/// [`recording_is_live`]. The audio is marked removed where it is, under
/// [`api::RetiredPass::LibraryRemoved`] -- never moved and never deleted --
/// see [`restore_retired_take`] for how one comes back. Audio already gone
/// from the tracks directory leaves nothing to mark, and the row is marked
/// removed all the same.
async fn remove_recording(
    shared: &shared::SharedState<'_>,
    recording_id: api::RecordingId,
) -> api::RemoveRecordingResponse {
    fn refused(reason: api::ActionRefusal) -> api::RemoveRecordingResponse {
        api::RemoveRecordingResponse {
            removed: false,
            refusal: Some(reason),
        }
    }

    if recording_is_live(shared, recording_id) {
        return refused(api::ActionRefusal::Recording);
    }

    let Some(recording) = shared.recording(recording_id) else {
        return refused(api::ActionRefusal::Missing);
    };

    if recording.removed {
        return refused(api::ActionRefusal::Removed);
    }

    if recording.file.is_empty() {
        return refused(api::ActionRefusal::Missing);
    }

    // Another recording still plays the file, so it is not set aside: this
    // one alone goes to Trash.
    if shared.file_in_use_elsewhere(recording_id, &recording.file) {
        shared.set_recording_removed(recording_id, true);
        return api::RemoveRecordingResponse {
            removed: true,
            refusal: None,
        };
    }

    let files = shared.track_files();
    let directory = files.directory().to_owned();
    let storage = files.storage.clone();
    let db = shared.db();
    let path = directory.join(&recording.file);

    // Whether the audio is there is asked on a blocking thread, its row is
    // written here, and the file is marked on a blocking thread again: the
    // database write must not be reached from down there, and audio already
    // gone is still not given a row.
    let retired = async {
        let present = {
            let storage = storage.clone();
            let path = path.clone();

            blocking::spawn("library-recording-present", move || storage.exists(&path)).await?
        };

        if !present {
            return Ok(());
        }

        let recorded = crate::tracks::retired::record(
            db.as_ref(),
            &directory,
            &path,
            api::RetiredPass::LibraryRemoved,
        )
        .await;

        blocking::spawn("remove-library-recording", move || {
            crate::tracks::retired::retire(
                &*storage,
                &directory,
                &path,
                api::RetiredPass::LibraryRemoved,
                recorded,
            )
        })
        .await?
    }
    .await;

    match retired {
        Ok(()) => {
            shared.set_recording_removed(recording_id, true);
            api::RemoveRecordingResponse {
                removed: true,
                refusal: None,
            }
        }
        Err(error) => {
            tracing::warn!(
                ?error,
                ?recording_id,
                "Removing a recording from the library"
            );
            refused(api::ActionRefusal::Failed)
        }
    }
}

/// **Point a recording whose audio file is missing at another file, on
/// request** -- see [`api::RelinkRecordingRequest`].
///
/// The file is copied into the takes folder under the recording's own file
/// name, as an import stores audio ([`crate::tracks::import::store`]), so
/// nothing else about the recording changes but what its header says and
/// how long it is. A file of a different length is answered with what the
/// relink would do to the takes that play it, and only taken once asked
/// again with `accept_frames` naming that same length. Its waveform is
/// rebuilt afterwards; a rebuild that fails leaves the relink done, and the
/// row's own Rebuild to try again.
///
/// `shared` should carry no origin: the takes this cuts are news to the
/// client that asked as much as to any other.
async fn relink_recording(
    shared: &shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    request: api::RelinkRecordingRequest,
) -> api::RelinkRecordingResponse {
    fn refused(reason: api::RelinkRefusal) -> api::RelinkRecordingResponse {
        api::RelinkRecordingResponse {
            relinked: false,
            refusal: Some(reason),
            length: None,
        }
    }

    let recording_id = request.recording_id;

    if recording_is_live(shared, recording_id) {
        return refused(api::RelinkRefusal::Recording);
    }

    let Some(recording) = shared.recording(recording_id) else {
        return refused(api::RelinkRefusal::Missing);
    };

    if recording.removed {
        return refused(api::RelinkRefusal::Removed);
    }

    if recording.file.is_empty()
        || recording_file_problem(shared, &recording) != Some(api::ActionRefusal::Missing)
    {
        return refused(api::RelinkRefusal::Present);
    }

    let from = std::path::PathBuf::from(request.path.trim());

    if !from.is_absolute() {
        return refused(api::RelinkRefusal::NotFound);
    }

    let files = shared.track_files();

    let described = {
        let files = files.clone();
        let from = from.clone();

        blocking::spawn("track-relink-describe", move || {
            let handle = match files.storage().open(&from) {
                Ok(handle) => handle,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Err(api::RelinkRefusal::NotFound);
                }
                Err(error) => {
                    tracing::warn!(?error, path = %from.display(), "Opening a file to relink to");
                    return Err(api::RelinkRefusal::Unreadable);
                }
            };

            crate::tracks::import::describe_wav_from(handle).map_err(|error| {
                tracing::warn!(?error, path = %from.display(), "Reading a file to relink to");
                api::RelinkRefusal::Unreadable
            })
        })
        .await
    };

    let imported = match described {
        Ok(Ok(imported)) => imported,
        Ok(Err(reason)) => return refused(reason),
        Err(error) => {
            tracing::warn!(?error, ?recording_id, "Reading a file to relink to");
            return refused(api::RelinkRefusal::Failed);
        }
    };

    if imported.rate != recording.rate {
        return refused(api::RelinkRefusal::Rate);
    }

    let length = (imported.frames != recording.frames).then(|| {
        let (shortened, stranded) = shared.relink_effect(recording_id, imported.frames);

        api::RelinkLength {
            expected_frames: recording.frames,
            found_frames: imported.frames,
            rate: imported.rate,
            shortened,
            stranded,
        }
    });

    if length.is_some() && request.accept_frames != Some(imported.frames) {
        return api::RelinkRecordingResponse {
            relinked: false,
            refusal: None,
            length,
        };
    }

    let Some(operation) = begin_recording_operation(
        shared,
        cache,
        recording_id,
        api::RecordingHistoryAction::Relinked,
    ) else {
        return refused(api::RelinkRefusal::Busy);
    };

    // Relinking reaches no other recording: one still naming the file this
    // one's own name would be leaves it a fresh one.
    let mut file = crate::tracks::recording_file(recording_id, recording.signal);

    if shared.file_named_elsewhere(recording_id, &file) {
        file = shared.free_file_for(recording_id, &file);
    }

    let copied = {
        let files = files.clone();
        let file = file.clone();

        blocking::spawn("track-relink-copy", move || {
            crate::tracks::import::copy_in(&files, &from, &file)
        })
        .await
    };

    let refusal = match copied {
        Ok(Ok(())) => None,
        Ok(Err(error)) => {
            tracing::warn!(?error, ?recording_id, "Relinking a recording");
            Some(api::RelinkRefusal::Failed)
        }
        Err(error) => {
            tracing::warn!(?error, ?recording_id, "Relinking a recording");
            Some(api::RelinkRefusal::Failed)
        }
    };

    if let Some(reason) = refusal {
        finish_recording_operation(
            shared,
            operation,
            api::RecordingHistoryOutcome::Failed,
            None,
        );
        return refused(reason);
    }

    if recording.file != file {
        shared.name_recording(recording_id, file.clone());
    }

    shared.relink_recording(recording_id, &imported);

    if let Err(error) = cache
        .rebuild(
            files.clone(),
            recording_id,
            file,
            imported.format,
            operation.reporter(),
        )
        .await
    {
        tracing::warn!(
            ?error,
            ?recording_id,
            "Rebuilding a waveform after a relink"
        );
    }

    finish_recording_operation(
        shared,
        operation,
        api::RecordingHistoryOutcome::Succeeded,
        None,
    );

    api::RelinkRecordingResponse {
        relinked: true,
        refusal: None,
        length,
    }
}

/// The recording row that still names the set-aside file `file`, if one does,
/// or whose file has that name where an earlier desk moved removed takes.
fn retired_recording(shared: &shared::SharedState<'_>, file: &str) -> Option<api::RecordingId> {
    let recordings = shared.recordings().lock();
    let mut naming = recordings
        .values()
        .filter(|recording| {
            recording.file == file
                || (!file.contains('/')
                    && crate::tracks::tree::file_name_of(&recording.file) == file)
        })
        .collect::<Vec<_>>();
    naming.sort_by_key(|recording| !recording.removed);
    naming.first().map(|recording| recording.id)
}

fn retired_file_stem(file: &str) -> &str {
    std::path::Path::new(file)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(file)
}

fn import_retired_recording(
    files: &crate::tracks::Files,
    recording_id: api::RecordingId,
    retired: &str,
    known: &crate::tracks::retired::Known,
) -> Result<crate::tracks::import::Imported> {
    let storage = files.storage();
    let wav = files.directory().join(crate::tracks::recording_file(
        recording_id,
        api::Signal::Audio,
    ));
    let midi = files.directory().join(crate::tracks::recording_file(
        recording_id,
        api::Signal::Midi,
    ));
    let flac = files
        .directory()
        .join(crate::tracks::flac_file(recording_id));
    if storage.exists(&wav) || storage.exists(&midi) || storage.exists(&flac) {
        anyhow::bail!("restored recording destination already exists");
    }
    let had_peaks = files
        .peaks_path(recording_id)
        .is_some_and(|path| storage.exists(&path));
    let result = crate::tracks::retired::take_back_with(
        storage,
        files.directory(),
        retired,
        known,
        |bytes| crate::tracks::import::store(files, recording_id, bytes),
    );
    if result.is_err() {
        for path in [&wav, &midi, &flac] {
            if storage.exists(path)
                && let Err(error) = storage.remove(path)
            {
                tracing::warn!(?error, ?path, "Cleaning failed restore output");
            }
        }
        if !had_peaks && let Err(error) = files.remove_peaks(recording_id) {
            tracing::warn!(?error, ?recording_id, "Cleaning failed restore waveform");
        }
    }
    result
}

/// Restore linked recordings under their existing identity; unlinked files
/// become visible library-only recordings under a fresh identity. A removed
/// recording with nothing set aside, its audio already gone when it was
/// removed, comes back as it was, still missing its audio.
#[cfg(test)]
async fn restore_retired_take(
    shared: &shared::SharedState<'_>,
    file: String,
) -> Result<api::RecordingId> {
    restore_retired_take_of(shared, file, None).await
}

/// Restore the Trash entry for `file`: `pick` alone where the entry is that
/// recording, or every removed recording on the file where it names none.
async fn restore_retired_take_of(
    shared: &shared::SharedState<'_>,
    file: String,
    pick: Option<api::RecordingId>,
) -> Result<api::RecordingId> {
    if let Some(id) = pick
        && !shared.recording(id).is_some_and(|r| {
            r.removed && (r.file == file || crate::tracks::tree::file_name_of(&r.file) == file)
        })
    {
        anyhow::bail!("{id:?} is not in Trash on {file}");
    }

    let files = shared.track_files();
    let directory = files.directory().to_owned();
    let storage = files.storage.clone();
    let db = shared.db();
    let known = Arc::new(crate::tracks::retired::known(db.as_ref()).await);

    let pass = {
        let directory = directory.clone();
        let storage = storage.clone();
        let file = file.clone();
        let known = known.clone();

        blocking::spawn("retired-take-pass", move || {
            crate::tracks::retired::pass_of(&*storage, &directory, &file, &known)
        })
        .await?
    };

    let named = pick.or_else(|| retired_recording(shared, &file));
    let held = named.is_some();
    let stem_id =
        named.or_else(|| crate::tracks::file::stem_recording_id(retired_file_stem(&file)));

    let id_held_elsewhere = !held && stem_id.is_some_and(|id| shared.recording(id).is_some());
    if held || (pass == api::RetiredPass::LibraryRemoved && !id_held_elsewhere) {
        let Some(recording_id) = stem_id else {
            return Err(anyhow::anyhow!(
                "retired recording filename has no recording id"
            ));
        };

        let unmarked = {
            let directory = directory.clone();
            let storage = storage.clone();
            let file = file.clone();
            let known = known.clone();

            blocking::spawn("unmark-library-recording", move || {
                crate::tracks::retired::unmark(&*storage, &directory, &file, &known)
            })
            .await??
        };

        if unmarked {
            crate::tracks::retired::forget(db.as_ref(), &file).await;
            shared.set_recording_removed(recording_id, false);

            if pick.is_none() {
                shared.restore_recordings_naming(&file);
            }

            return Ok(recording_id);
        }

        let set_aside = {
            let directory = directory.clone();
            let storage = storage.clone();
            let file = file.clone();
            let known = known.clone();

            blocking::spawn("retired-take-set-aside", move || {
                crate::tracks::retired::is_set_aside(&*storage, &directory, &file, &known)
            })
            .await?
        };

        if held && !set_aside {
            shared.set_recording_removed(recording_id, false);

            if pick.is_none() {
                shared.restore_recordings_naming(&file);
            }

            return Ok(recording_id);
        }

        let taken = files.clone();
        let restoring = file.clone();

        let imported = blocking::spawn("restore-library-recording", move || {
            import_retired_recording(&taken, recording_id, &restoring, &known)
        })
        .await??;

        crate::tracks::retired::forget(db.as_ref(), &file).await;

        if held {
            shared.name_recording(recording_id, imported.file(recording_id));
        }

        shared.set_recording_removed(recording_id, false);
        return Ok(recording_id);
    }

    let orphaned_id = stem_id.filter(|id| shared.recording(*id).is_none());
    let recording_id = api::RecordingId::random();
    let started = crate::tracks::file::now_millis();
    let taken = files.clone();

    let restoring = file.clone();

    let imported = blocking::spawn("restore-retired-take", move || {
        let imported = import_retired_recording(&taken, recording_id, &restoring, &known)?;
        if let Some(old_id) = orphaned_id
            && let Err(error) = taken.remove_peaks(old_id)
        {
            tracing::warn!(?error, ?old_id, "Removing a restored orphan waveform cache");
        }
        anyhow::Ok(imported)
    })
    .await??;

    crate::tracks::retired::forget(db.as_ref(), &file).await;

    shared.add_library_recording(recording_id, &imported, started);
    Ok(recording_id)
}

#[cfg(test)]
mod tests {
    use super::{
        Import, apply_track_feed, apply_track_tap, percent_decoded, restored_history_target,
        take_player_error,
    };

    /// **An import says what the uploaded file was called and where it is
    /// filed**, spelled as the browser's `encodeURIComponent` spells it.
    #[test]
    fn an_import_reads_its_file_name_and_folder() {
        let import = Import::parse(Some(
            "name=Kick%20%26%20Snare%20%C3%A9.wav&folder=Drums%2FKit",
        ));

        assert_eq!(import.name.as_deref(), Some("Kick & Snare \u{e9}.wav"));
        assert_eq!(import.folder, "Drums/Kit");
        assert!(import.track.is_none());

        assert_eq!(percent_decoded("plain"), Some(String::from("plain")));
        assert_eq!(percent_decoded("bad%2"), None);
        assert_eq!(percent_decoded("bad%zz"), None);
        assert_eq!(percent_decoded("%FF"), None, "not UTF-8");
    }

    #[test]
    fn track_audio_layout_event_reports_authoritative_value() {
        let id = api::TrackId::new(1);
        let mut track =
            crate::shared::Track::new(id, 0, String::new(), None, api::Insertion::PostFader);
        for layout in [
            api::TrackAudioLayout::None,
            api::TrackAudioLayout::Mono,
            api::TrackAudioLayout::Stereo,
        ] {
            track.audio_layout = layout;
            let event = super::track_event(id, &track);
            let bytes = musli::descriptive::to_vec(&event).unwrap();
            let decoded: api::StateEvent = musli::descriptive::from_slice(&bytes).unwrap();
            let api::StateEvent::TrackUpdated(event) = decoded else {
                panic!("track event")
            };
            assert_eq!(event.track_id, id);
            assert_eq!(event.audio_layout, layout);
            assert_eq!(event.capture, api::TrackCapture::Both);
        }
    }

    /// **A reset arriving as a request resolves per strip, and the narrowing
    /// belongs below this layer.** The state layer has always resolved the
    /// sentinel per strip, but the handler narrowed it with `to_tap()` first,
    /// so every reset landed on post-fader instead. Neither
    /// `a_reset_tap_lands_where_a_fresh_track_on_that_strip_lands` nor
    /// `a_reset_playback_or_feed_point_resolves_rather_than_storing_the_sentinel`
    /// could see that: both call the state directly and so sit under the
    /// translation that broke. This one drives the handler's own translation,
    /// and an output port -- the one strip whose default really is
    /// post-fader-plus-fx -- is checked alongside a bus so that answering
    /// post-fader everywhere fails here.
    #[test]
    fn a_reset_sent_as_a_request_resolves_per_strip() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("a desk");
        let state = shared.shared();

        let bus = api::TrackTarget::Bus {
            id: *config.buses.keys().next().expect("the seeded main bus"),
        };
        let input = api::TrackTarget::Port {
            id: state.add_port(api::Direction::Input, api::Kind::Stereo, false),
        };
        let output = api::TrackTarget::Port {
            id: state.add_port(api::Direction::Output, api::Kind::Stereo, false),
        };

        let tap = |track_id| {
            state
                .tracks()
                .lock()
                .get(&track_id)
                .expect("the lane")
                .insertion
        };

        for (strip, default, what) in [
            (bus, api::Insertion::PreFader, "a bus"),
            (input, api::Insertion::PreFader, "an input port"),
            (output, api::Insertion::PostFaderEffects, "an output port"),
        ] {
            let track_id = state
                .add_track(Some(strip), api::Insertion::PostFader)
                .expect("a lane");

            assert_eq!(tap(track_id), api::Insertion::PostFader);

            apply_track_tap(
                &state,
                api::SetTrackTapRequest {
                    track_id,
                    target: Some(strip),
                    insertion: api::Insertion::Unknown,
                    channels: api::ChannelMap::AUTO,
                },
            );

            assert_eq!(
                tap(track_id),
                default,
                "a tap reset requested on {what} did not land where a fresh lane there does"
            );

            apply_track_feed(
                &state,
                api::SetTrackFeedRequest {
                    track_id,
                    feed: Some(api::TrackFeed {
                        target: strip,
                        insertion: api::Insertion::Unknown,
                    }),
                },
            );

            assert_eq!(
                state
                    .tracks()
                    .lock()
                    .get(&track_id)
                    .expect("the lane")
                    .feeds(),
                Some((strip, default)),
                "a feed point reset requested onto {what} did not take that strip's default"
            );
        }
    }

    #[tokio::test]
    async fn completing_a_file_operation_records_one_durable_entry_with_its_start_time() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (id, _) = state
            .begin_recording(track, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        let cache = crate::tracks::peaks::Cache::default();
        let operation = super::begin_recording_operation(
            &state,
            &cache,
            id,
            api::RecordingHistoryAction::Checked,
        )
        .unwrap();
        let started = operation.entry().started;
        assert!(state.recording_history(id).unwrap().is_empty());
        assert!(cache.operations.snapshot().operations[0].outcome.is_none());
        super::finish_recording_operation(
            &state,
            operation,
            api::RecordingHistoryOutcome::Failed,
            None,
        );
        let history = state.recording_history(id).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].at, started);
        assert_eq!(history[0].outcome, api::RecordingHistoryOutcome::Failed);
        assert_eq!(
            cache.operations.snapshot().operations[0].outcome,
            Some(api::RecordingHistoryOutcome::Failed)
        );
        assert!(
            crate::tracks::peaks::Cache::default()
                .operations
                .snapshot()
                .operations
                .is_empty()
        );
    }

    #[test]
    fn restart_launch_rejects_missing_executable() {
        let error = super::launch_restart_with(
            "/definitely/missing/livemix",
            std::iter::empty::<std::ffi::OsString>(),
        )
        .expect_err("missing executable must refuse");
        assert!(!error.to_string().is_empty());
    }

    #[test]
    fn autostart_failure_causes_are_categorized() {
        assert_eq!(
            super::autostart_refusal(autostart::SetFailure::WritingEntry),
            api::AutostartRefusal::WritingEntry
        );
        assert_eq!(
            super::autostart_refusal(autostart::SetFailure::Failed),
            api::AutostartRefusal::Failed
        );
    }

    #[test]
    fn history_outcome_preserves_success_failure_and_refusal() {
        assert_eq!(
            super::history_outcome(None),
            api::RecordingHistoryOutcome::Succeeded
        );
        assert_eq!(
            super::history_outcome(Some(api::ActionRefusal::Failed)),
            api::RecordingHistoryOutcome::Failed
        );
        assert_eq!(
            super::history_outcome(Some(api::ActionRefusal::Missing)),
            api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Missing)
        );
    }

    #[test]
    fn fresh_restore_history_targets_the_new_recording_id() {
        let fresh = api::RecordingId::new(91);
        let old = api::RecordingId::new(12);
        let (target, refusal) =
            restored_history_target(Ok(fresh), Some(old), |_| api::ActionRefusal::Failed);
        assert_eq!(target, Some(fresh));
        assert_eq!(refusal, None);
    }

    #[test]
    fn take_player_error_causes_are_categorized() {
        let cases = [
            ("Player load was superseded", api::TakePlayerError::Busy),
            ("Bus has no audio channels", api::TakePlayerError::NoAudio),
            ("Port has no audio channels", api::TakePlayerError::NoAudio),
            ("No take is loaded", api::TakePlayerError::Missing),
            ("No such bus", api::TakePlayerError::Missing),
            ("No such port", api::TakePlayerError::Missing),
            (
                "WAV header is unavailable",
                api::TakePlayerError::Unreadable,
            ),
            (
                "FLAC header is unavailable",
                api::TakePlayerError::Unreadable,
            ),
            (
                "unsupported player channel count",
                api::TakePlayerError::UnsupportedChannels,
            ),
            (
                "completed WAV has no final length",
                api::TakePlayerError::Unreadable,
            ),
            (
                "take is too long to load into memory",
                api::TakePlayerError::TooLong,
            ),
            ("an unknown player failure", api::TakePlayerError::Failed),
        ];
        for (cause, expected) in cases {
            assert_eq!(take_player_error(&anyhow::anyhow!(cause)), expected);
        }
    }
    use super::{
        Export, check_recording, rebuild_peaks, recording_event, recording_file_problem,
        relink_recording, remove_recording, repair_recording, repair_recording_with_progress,
        restore_retired_take, reveal_take_target,
    };

    #[test]
    fn reveal_take_target_classifies_all_prelaunch_cases() {
        let missing = std::path::PathBuf::from("/definitely/missing/livemix-takes");
        assert_eq!(
            reveal_take_target(false, None),
            Err(api::RevealRefusal::MissingRecording)
        );
        assert_eq!(
            reveal_take_target(false, Some(missing.clone())),
            Err(api::RevealRefusal::MissingRecording)
        );
        assert_eq!(
            reveal_take_target(true, None),
            Err(api::RevealRefusal::MissingDirectory)
        );
        assert_eq!(
            reveal_take_target(true, Some(missing)),
            Err(api::RevealRefusal::MissingDirectory)
        );
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            reveal_take_target(true, Some(directory.path().to_owned())),
            Ok(directory.path().to_owned())
        );
    }
    use crate::tracks::wav;

    #[tokio::test]
    async fn take_player_load_uses_the_configured_storage_and_keeps_a_working_player_on_error() {
        use crate::storage::Storage;
        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));
        let mut writer = wav::Writer::new(
            memory
                .create(std::path::Path::new("/takes/one.wav"))
                .unwrap(),
            wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .unwrap();
        for _ in 0..8 {
            writer.write_sample(0.25f32).unwrap();
        }
        writer.finalize().unwrap();
        let id = *state.buses().lock().keys().next().unwrap();
        let target = api::TrackTarget::Bus { id };
        let request = api::LoadTakePlayerRequest {
            target,
            path: "one.wav".into(),
            insertion: api::Insertion::PostFaderEffects,
        };
        super::load_take_player(&state, &request).await.unwrap();
        let loaded = state.take_player(target).player.unwrap();
        assert_eq!(loaded.path, "/takes/one.wav");
        assert_eq!(loaded.frames, 8);
        assert!(!loaded.playing);
        state
            .control_take_player(target, api::TakePlayerCommand::Play, 0)
            .unwrap();
        let missing = api::LoadTakePlayerRequest {
            target,
            path: "missing.wav".into(),
            insertion: api::Insertion::PostFaderEffects,
        };
        assert!(super::load_take_player(&state, &missing).await.is_err());
        assert!(state.take_player(target).player.unwrap().playing);
        // The finalized prefix of a recording is not proof that its writer stopped.
        let track = state
            .add_track(Some(target), api::Insertion::PreFader)
            .unwrap();
        let (recording, _) = state
            .begin_recording(track, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.name_recording(recording, "one.wav".into());
        super::load_take_player(&state, &request).await.unwrap();
        let player = state
            .buses()
            .lock()
            .get(&id)
            .unwrap()
            .take_player
            .clone()
            .unwrap();
        let mut playback = player.attach();
        player.command(api::TakePlayerCommand::Play);
        crate::tracks::player::poll(&shared);
        let mut scratch = crate::mixer::Scratch::preallocated();
        scratch.begin(1, 8);
        playback.inject_scratch(&mut scratch, 48_000, 8);
        assert_eq!(scratch.channels[0], [0.25; 8]);
        assert!(
            player.state(48_000, 0).playing,
            "A flushed header is not EOF"
        );
    }

    /// **A finished take whose file has no audio data loads like any other
    /// finished take -- it is not an error, just nothing to play.** The take
    /// player (93dd7ee4) tells this state apart from a load failure by
    /// `TakePlayerState::frames` being zero on an answer that carries no
    /// error at all, so the load itself has to stay clean for a file this
    /// empty, not fail the way an unreadable one does.
    #[tokio::test]
    async fn a_finished_take_with_no_audio_data_loads_without_error() {
        use crate::storage::Storage;
        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));
        wav::Writer::new(
            memory
                .create(std::path::Path::new("/takes/empty.wav"))
                .unwrap(),
            wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .unwrap()
        .finalize()
        .unwrap();
        let id = *state.buses().lock().keys().next().unwrap();
        let target = api::TrackTarget::Bus { id };
        let request = api::LoadTakePlayerRequest {
            target,
            path: "empty.wav".into(),
            insertion: api::Insertion::PostFaderEffects,
        };
        super::load_take_player(&state, &request)
            .await
            .expect("an empty but well-formed WAV is not a load failure");
        let loaded = state.take_player(target).player.unwrap();
        assert_eq!(loaded.frames, 0);
        assert!(!loaded.playing);
    }

    /// **A take whose file is genuinely unreadable fails the same way every
    /// time it is tried, word for word** -- unlike the empty-but-valid case
    /// above, this is a real load error (70741b5e). That stability is what a
    /// client-side "report it once" can key on: comparing this message
    /// against the last one it saw for the recording is enough to tell a
    /// repeat of the same failure from a new, different one.
    #[tokio::test]
    async fn a_broken_takes_load_error_reads_the_same_on_every_attempt() {
        use crate::storage::Storage;
        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));
        // A RIFF/WAVE header that never reaches a `fmt ` or `data` chunk --
        // what a recording left with nothing more than its container tag
        // written, e.g. from a crash before the writer got any further.
        memory
            .write(
                std::path::Path::new("/takes/broken.wav"),
                b"RIFF\x04\0\0\0WAVE",
            )
            .unwrap();
        let id = *state.buses().lock().keys().next().unwrap();
        let target = api::TrackTarget::Bus { id };
        let request = api::LoadTakePlayerRequest {
            target,
            path: "broken.wav".into(),
            insertion: api::Insertion::PostFaderEffects,
        };
        let first = super::load_take_player(&state, &request)
            .await
            .unwrap_err()
            .to_string();
        let second = super::load_take_player(&state, &request)
            .await
            .unwrap_err()
            .to_string();
        assert_eq!(first, second);
    }

    /// **A burst of concurrent asks for the same take, all landing on its
    /// broken `.peaks` summary at once, warns about it once, not once per
    /// asker** (70741b5e). This is the actual repeating source behind "a
    /// persistent error being repeated in the log": the lane sends one
    /// `SnippetPeaks` ask per `(snippet, part)` a take is drawn as, and
    /// nothing coalesces them, so a multi-part take with a summary that
    /// cannot be read used to log "Rebuilding an unreadable waveform
    /// summary" as many times as it had parts on screen, every time they were
    /// all asked for together. A single, already-broken summary and no
    /// concurrent askers (`a_finished_take_with_no_audio_data_loads_without_error`,
    /// `a_broken_takes_load_error_reads_the_same_on_every_attempt`) never
    /// showed this: it only appears under the race.
    #[tokio::test]
    async fn concurrent_asks_for_a_broken_summary_warn_only_once() {
        use crate::storage::Storage;
        use crate::tracks::peaks::Cache;
        use crate::tracks::wav;

        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let mut writer = wav::Writer::new(
            memory
                .create(std::path::Path::new("/takes/take.wav"))
                .unwrap(),
            wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .unwrap();
        for n in 0..8 {
            writer.write_sample(n as f32 / 10.0).unwrap();
        }
        writer.finalize().unwrap();
        memory
            .write(
                &crate::testing::peaks_path(api::RecordingId::new(1)),
                b"not a peaks file",
            )
            .unwrap();

        let cache = std::sync::Arc::new(Cache::default());
        let placement = std::sync::Arc::new(crate::shared::Placement {
            recording_id: api::RecordingId::new(1),
            file: "take.wav".into(),
            offset: 0,
            len: 8,
            recording: false,
        });

        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..4 {
            let cache = cache.clone();
            let placement = placement.clone();
            let memory = memory.clone();
            tasks.spawn(async move {
                cache
                    .window(
                        &crate::tracks::Files {
                            storage: memory,
                            directory: "/takes".into(),
                            peaks_directory: crate::testing::PEAKS.into(),
                        },
                        &placement,
                        100,
                        0,
                        10,
                    )
                    .await
                    .is_some()
            });
        }
        // A regression in the dedup guard is a deadlock, not a slow pass --
        // bound it so that shows up as a failure rather than eating the
        // whole suite's run.
        let results: Vec<_> =
            tokio::time::timeout(std::time::Duration::from_secs(10), tasks.join_all())
                .await
                .expect("the concurrent asks must not deadlock on the warn-once guard");
        assert!(
            results.iter().all(|&answered| !answered),
            "a broken summary must return no-data without rebuilding in the request: {results:?}"
        );
    }

    /// **A rebuild refuses a take that is still being written**, rather than
    /// reading a file the live writer has not finished with -- `rebuild_peaks`
    /// is a finished-file path, and a live take's summary already comes from
    /// the writer instead.
    #[tokio::test]
    async fn a_rebuild_refuses_a_take_still_recording() {
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, _snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();

        let cache = Cache::default();
        let response = rebuild_peaks(&state, &cache, recording_id).await;
        assert!(
            !response.rebuilt,
            "still recording -- nothing to rebuild yet"
        );
        assert_eq!(response.refusal, Some(api::ActionRefusal::Recording));
    }

    /// **A rebuild names nothing for a recording that names no take.**
    #[tokio::test]
    async fn a_rebuild_answers_nothing_for_an_unknown_recording() {
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let cache = Cache::default();
        let response = rebuild_peaks(&state, &cache, api::RecordingId::random()).await;
        assert!(!response.rebuilt);
        assert_eq!(response.refusal, Some(api::ActionRefusal::Missing));
    }

    /// **A removal refuses a take that is still being written**, same as a
    /// rebuild -- `remove_recording` is a finished-file path too.
    #[tokio::test]
    async fn a_remove_refuses_a_recording_still_recording() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, _snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();

        let response = remove_recording(&state, recording_id).await;
        assert!(
            !response.removed,
            "still recording -- nothing to remove yet"
        );
        assert_eq!(response.refusal, Some(api::ActionRefusal::Recording));
    }

    /// **A removal names nothing for a recording that names no take.**
    #[tokio::test]
    async fn a_remove_answers_nothing_for_an_unknown_recording() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let response = remove_recording(&state, api::RecordingId::random()).await;
        assert!(!response.removed);
        assert_eq!(response.refusal, Some(api::ActionRefusal::Missing));
    }

    /// **A recording whose file is gone is relinked to a shorter file only
    /// once the length is accepted**, and then the take running past the new
    /// end is cut to it while the one starting past it is left where it was.
    #[tokio::test]
    async fn relinking_to_a_shorter_file_warns_then_cuts_the_takes_that_run_past_it() {
        use crate::storage::Storage;
        use crate::tracks::import::Imported;

        const DIRECTORY: &str = "/takes";

        fn write(memory: &crate::storage::Memory, path: &std::path::Path, frames: usize) {
            let mut writer = wav::Writer::new(
                memory.create(path).expect("a file to write"),
                wav::WavSpec {
                    channels: 1,
                    sample_rate: 48_000,
                    bits_per_sample: 32,
                    sample_format: wav::SampleFormat::Float,
                },
            )
            .expect("a WAV writer");
            for _ in 0..frames {
                writer.write_sample(0.0f32).expect("a sample");
            }
            writer.finalize().expect("a finished WAV");
        }

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();

        let recording_id = api::RecordingId::random();
        let started = 0;
        let wav_path = std::path::Path::new(DIRECTORY).join(crate::tracks::recording_file(
            recording_id,
            api::Signal::Audio,
        ));
        write(&memory, &wav_path, 1000);

        let imported = Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1000,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        let whole = state
            .import_recording(recording_id, track_id, 0, &imported, started)
            .expect("a take on the lane");
        let late = state
            .place_library_recording(recording_id, track_id, 2000)
            .expect("a second take");
        state.resize_snippet(late, 2000, 0, 800, 200);

        let cache = crate::tracks::peaks::Cache::default();
        let request = |path: &str, accept_frames| api::RelinkRecordingRequest {
            recording_id,
            path: path.to_string(),
            accept_frames,
        };

        let present = relink_recording(&state, &cache, request("/elsewhere/new.wav", None)).await;
        assert_eq!(present.refusal, Some(api::RelinkRefusal::Present));

        memory.remove(&wav_path).expect("the file goes");

        let absent = relink_recording(&state, &cache, request("/elsewhere/new.wav", None)).await;
        assert_eq!(absent.refusal, Some(api::RelinkRefusal::NotFound));

        write(&memory, std::path::Path::new("/elsewhere/new.wav"), 600);

        let warned = relink_recording(&state, &cache, request("/elsewhere/new.wav", None)).await;
        assert!(!warned.relinked, "a different length is asked about first");
        assert_eq!(warned.refusal, None);
        assert_eq!(
            warned.length,
            Some(api::RelinkLength {
                expected_frames: 1000,
                found_frames: 600,
                rate: 48_000,
                shortened: 1,
                stranded: 1,
            })
        );
        assert!(
            !memory.exists(&wav_path),
            "nothing is copied before accepting"
        );

        let stale =
            relink_recording(&state, &cache, request("/elsewhere/new.wav", Some(700))).await;
        assert!(!stale.relinked, "accepting another length is asked again");

        let relinked =
            relink_recording(&state, &cache, request("/elsewhere/new.wav", Some(600))).await;
        assert!(relinked.relinked);
        assert_eq!(relinked.refusal, None);

        assert!(
            memory.exists(&wav_path),
            "copied in under the recording's name"
        );
        assert!(
            memory.exists(std::path::Path::new("/elsewhere/new.wav")),
            "the file it came from is left where it was"
        );
        assert_eq!(state.recording(recording_id).unwrap().frames, 600);

        let tracks = state.tracks().lock();
        let snippets = &tracks.get(&track_id).unwrap().snippets;
        assert_eq!(snippets[&whole].len(), 600, "cut to the new end");
        assert_eq!(snippets[&late].offset(), 800, "left where it was");
        assert_eq!(snippets[&late].len(), 200);
    }

    /// **Removing a recording still in use marks its audio removed where it is
    /// rather than deleting it, and leaves the take that plays it exactly where
    /// it is** -- on its lane, still naming a recording row that survives
    /// (marked [`removed`](shared::Recording::removed) rather than deleted),
    /// which is now the one thing wrong with it, per the reporter's decision that a
    /// broken take is the cost of removing library audio still in use rather
    /// than silently retiring lanes the user never touched. Restoring the
    /// same file from the retired list clears that mark -- no new track, no
    /// new take -- so the same take resolves a real file again.
    #[tokio::test]
    async fn removing_a_recording_still_in_use_sets_it_aside_and_restoring_it_fixes_the_same_take()
    {
        use crate::storage::Storage;
        use crate::tracks::file;
        use crate::tracks::import::Imported;

        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();

        let recording_id = api::RecordingId::random();
        let started = 0;
        let wav_path = std::path::Path::new(DIRECTORY).join(crate::tracks::recording_file(
            recording_id,
            api::Signal::Audio,
        ));

        let mut writer = wav::Writer::new(
            memory.create(&wav_path).expect("a file to write"),
            wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .expect("a WAV writer");
        for _ in 0..5 {
            writer.write_sample(0.0f32).expect("a sample");
        }
        writer.finalize().expect("a finished WAV");

        let imported = Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 5,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        let snippet_id = state
            .import_recording(recording_id, track_id, 0, &imported, started)
            .expect("a take on the lane");

        assert!(state.recording(recording_id).is_some(), "in place first");

        let response = remove_recording(&state, recording_id).await;
        assert!(response.removed, "in use is not a reason to refuse");
        assert_eq!(response.refusal, None);

        assert!(
            state
                .recording(recording_id)
                .expect("still in the row")
                .removed,
            "removed from the library -- the row survives so the take that \
             still names it keeps naming something, just not a file that is \
             still there to read"
        );
        assert!(
            memory.open(&wav_path).is_ok(),
            "the audio stays where it is, only marked removed"
        );
        assert_eq!(
            recording_file_problem(&state, &state.recording(recording_id).unwrap()),
            Some(api::ActionRefusal::Removed),
            "and the take reads as removed, not as playing"
        );

        {
            let tracks = state.tracks().lock();
            let still_there = tracks
                .get(&track_id)
                .expect("the lane")
                .snippets
                .get(&snippet_id)
                .expect("the take is untouched by a removal, not retired off its lane");
            assert_eq!(
                still_there.recording_id(),
                recording_id,
                "the take still names the removed recording"
            );
        }

        let listed = crate::tracks::retired::list(
            &*memory,
            std::path::Path::new(DIRECTORY),
            &crate::tracks::retired::Known::new(),
        )
        .expect("a listing");
        assert_eq!(listed.len(), 1, "the audio is kept, not deleted");
        assert_eq!(listed[0].pass, api::RetiredPass::LibraryRemoved);
        assert_eq!(
            listed[0].file,
            crate::tracks::recording_file(recording_id, api::Signal::Audio)
        );

        restore_retired_take(&state, listed[0].file.clone())
            .await
            .expect("a restore");

        let restored = state
            .recording(recording_id)
            .expect("the same id is back in the library");
        assert_eq!(
            restored.file,
            crate::tracks::recording_file(recording_id, api::Signal::Audio)
        );
        assert!(!restored.removed, "restored, so no longer marked removed");

        assert!(
            memory.read(&wav_path).is_ok(),
            "the audio is back where the take on the lane already looks for it"
        );

        assert!(
            crate::tracks::retired::list(
                &*memory,
                std::path::Path::new(DIRECTORY),
                &crate::tracks::retired::Known::new()
            )
            .expect("a listing")
            .is_empty(),
            "restored, so no longer retired"
        );

        {
            let tracks = state.tracks().lock();
            assert_eq!(tracks.len(), 1);
            assert_eq!(
                tracks
                    .get(&track_id)
                    .expect("the lane")
                    .snippets
                    .get(&snippet_id)
                    .expect("still the same take")
                    .recording_id(),
                recording_id,
                "the restore fixed the existing take rather than making a new one"
            );
        }

        // A startup retirement of a file this desk holds no row for is
        // restored onto a fresh recording id.  The history entry must follow
        // that authoritative id, not the old stem.
        let stranger = file::stem(started, api::RecordingId::random());
        let stranger_path = file::wav_path(std::path::Path::new(DIRECTORY), &stranger);
        memory
            .write(&stranger_path, &memory.read(&wav_path).expect("the audio"))
            .expect("a copy under a name no row holds");
        crate::tracks::retired::retire(
            &*memory,
            std::path::Path::new(DIRECTORY),
            &stranger_path,
            api::RetiredPass::Startup,
            crate::tracks::retired::Recorded::No,
        )
        .expect("retire for fresh-id restore");
        let startup = crate::tracks::retired::list(
            &*memory,
            std::path::Path::new(DIRECTORY),
            &crate::tracks::retired::Known::new(),
        )
        .expect("list startup retirement")
        .into_iter()
        .find(|entry| entry.pass == api::RetiredPass::Startup)
        .expect("startup retirement");
        let fresh = restore_retired_take(&state, startup.file)
            .await
            .expect("fresh restore");
        assert_ne!(fresh, recording_id);
        state.add_recording_history(
            fresh,
            api::RecordingHistoryAction::Restored,
            api::RecordingHistoryOutcome::Succeeded,
            None,
        );
        assert!(state.recording(fresh).is_some_and(|recording| {
            matches!(
                recording.history.last(),
                Some(api::RecordingHistoryEntry {
                    action: api::RecordingHistoryAction::Restored,
                    outcome: api::RecordingHistoryOutcome::Succeeded,
                    ..
                })
            )
        }));
    }

    /// **Audio set aside while the library still holds its row comes back
    /// under that row.** The user's own desk listed a recording whose audio a
    /// scratch desk had moved into the set-aside folder, with no note beside
    /// it and no record in this database. Restore still finds it, and brings
    /// it back where the take on the lane already looks, rather than onto a
    /// fresh lane under a new id that leaves the old take silent.
    #[tokio::test]
    async fn audio_set_aside_behind_the_librarys_back_restores_under_its_own_row() {
        use crate::storage::Storage;
        use crate::tracks::import::Imported;

        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();

        let recording_id = api::RecordingId::random();
        let started = 0;
        let wav_path = std::path::Path::new(DIRECTORY).join(crate::tracks::recording_file(
            recording_id,
            api::Signal::Audio,
        ));

        let mut writer = wav::Writer::new(
            memory.create(&wav_path).expect("a file to write"),
            wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .expect("a WAV writer");
        for _ in 0..5 {
            writer.write_sample(0.0f32).expect("a sample");
        }
        writer.finalize().expect("a finished WAV");

        let imported = Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 5,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        let snippet_id = state
            .import_recording(recording_id, track_id, 0, &imported, started)
            .expect("a take on the lane");

        let peaks = state.track_files().peaks_path(recording_id).unwrap();
        memory.write(&peaks, b"old summary").unwrap();

        let set_aside = crate::tracks::retired::directory(std::path::Path::new(DIRECTORY))
            .join(format!("{recording_id}.wav"));
        memory
            .rename(&wav_path, &set_aside)
            .expect("moved aside by somebody else, with no note");

        let listed = crate::tracks::retired::list(
            &*memory,
            std::path::Path::new(DIRECTORY),
            &crate::tracks::retired::Known::new(),
        )
        .expect("a listing");
        assert_eq!(listed.len(), 1, "Restore can find it: {listed:?}");
        assert_eq!(listed[0].file, format!("{recording_id}.wav"));

        let restored = restore_retired_take(&state, listed[0].file.clone())
            .await
            .expect("a restore");

        assert!(
            memory.exists(&peaks),
            "waveform remains keyed by the existing recording id"
        );
        assert_ne!(memory.read(&peaks).unwrap(), b"old summary");
        assert_eq!(restored, recording_id, "back under the row the take names");
        assert!(
            memory.read(&wav_path).is_ok(),
            "the audio is back where the take already looks for it"
        );
        assert_eq!(
            state.tracks().lock().len(),
            1,
            "no fresh lane was made for it"
        );
        assert_eq!(
            state.tracks().lock()[&track_id].snippets[&snippet_id].recording_id(),
            recording_id
        );
    }

    /// **A recording whose audio is already gone from the tracks directory
    /// still leaves the library when asked** -- the desk the card was
    /// reported from listed recordings whose files had been set aside long
    /// before, and every removal of one failed on setting aside a file that
    /// was no longer there, so the row could never go.
    #[tokio::test]
    async fn removing_a_recording_whose_audio_is_already_set_aside_takes_it_out_of_the_library() {
        use crate::storage::Storage;
        use crate::tracks::import::Imported;

        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();

        let recording_id = api::RecordingId::random();
        let started = 0;
        let wav_path = std::path::Path::new(DIRECTORY).join(crate::tracks::recording_file(
            recording_id,
            api::Signal::Audio,
        ));
        memory.write(&wav_path, b"audio").expect("a file to write");

        let imported = Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 5,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        state
            .import_recording(recording_id, track_id, 0, &imported, started)
            .expect("a take on the lane");

        crate::tracks::retired::retire(
            &*memory,
            std::path::Path::new(DIRECTORY),
            &wav_path,
            api::RetiredPass::Startup,
            crate::tracks::retired::Recorded::No,
        )
        .expect("the audio set aside before anybody asked for a removal");

        assert!(
            state
                .library_recordings()
                .iter()
                .any(|listed| listed.recording_id == recording_id),
            "still listed, which is what the user was trying to fix"
        );

        let response = remove_recording(&state, recording_id).await;
        assert_eq!(response.refusal, None);
        assert!(response.removed);

        assert!(
            state
                .recording(recording_id)
                .expect("the row survives a removal")
                .removed
        );
        assert!(
            !state
                .library_recordings()
                .iter()
                .any(|listed| listed.recording_id == recording_id),
            "gone from the library"
        );

        let listed = crate::tracks::retired::list(
            &*memory,
            std::path::Path::new(DIRECTORY),
            &crate::tracks::retired::Known::new(),
        )
        .expect("a listing");
        assert_eq!(listed.len(), 1, "the set-aside audio is left alone");
        assert_eq!(
            listed[0].file,
            crate::tracks::recording_file(recording_id, api::Signal::Audio)
        );
    }

    /// **A recording removed while its audio was already gone is in Trash**,
    /// can be restored from there, and deleted for good from there. With no
    /// file to set aside, removing one only marked its row, and Trash, which
    /// only listed files, never showed it.
    #[tokio::test]
    async fn a_recording_removed_without_its_audio_is_listed_in_trash_and_restorable() {
        use crate::tracks::import::Imported;
        use crate::tracks::retired;

        const DIRECTORY: &str = "/takes";
        let tracks = std::path::Path::new(DIRECTORY);

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let db = crate::Db::open(format!(
            "file:trash-without-audio-{}?mode=memory&cache=shared",
            api::RecordingId::random()
        ))
        .expect("a database");
        shared.set_db(db);
        let state = shared.shared();
        state.set_tracks_directory(tracks.to_path_buf());

        let imported = Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 5,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        let add = || {
            let id = api::RecordingId::random();
            state.add_library_recording(id, &imported, 1);
            id
        };
        let restored = add();
        let deleted = add();
        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let named = api::RecordingId::random();
        state
            .import_recording(named, track_id, 0, &imported, 1)
            .expect("a take on the lane");

        for id in [restored, deleted, named] {
            let response = remove_recording(&state, id).await;
            assert_eq!(response.refusal, None);
            assert!(response.removed);
        }

        let file = |id| state.recording(id).expect("a row").file;

        let in_trash = async || {
            let known = retired::known(state.db().as_ref()).await;
            let mut files =
                retired::trash(&*memory, tracks, &known, &retired::removed_rows(&state))
                    .expect("a listing")
                    .into_iter()
                    .map(|take| take.file)
                    .collect::<Vec<_>>();
            files.sort();
            files
        };

        let mut all = vec![file(restored), file(deleted), file(named)];
        all.sort();
        assert_eq!(in_trash().await, all, "every removal is in Trash");

        restore_retired_take(&state, file(restored))
            .await
            .expect("a restore");
        assert!(
            !state.recording(restored).expect("the row").removed,
            "back in the Library, still missing its audio"
        );

        retired::remove_for_good(&state, Some(file(deleted)))
            .await
            .expect("a delete");
        assert!(state.recording(deleted).is_none(), "nothing names it");

        retired::remove_for_good(&state, Some(file(named)))
            .await
            .expect("a delete");
        assert!(
            state.recording(named).is_some(),
            "the take on the lane still names it"
        );

        assert_eq!(
            in_trash().await,
            Vec::<String>::new(),
            "restored and deleted ones leave Trash"
        );
    }

    /// **A rebuild on a finished take reads the audio and replaces whatever
    /// summary was already stored** -- the whole point of an explicit rebuild
    /// button is to discard a stale or wrong `.peaks` file, not to trust it.
    #[tokio::test]
    async fn a_rebuild_replaces_a_stale_summary_from_the_audio() {
        use crate::storage::Storage;
        use crate::tracks::file;
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.finish_recording(recording_id, snippet_id, 4);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "take.wav".to_string();
            recording.format = api::SampleFormat::Float32;
        }

        let mut writer = wav::Writer::new(
            memory
                .create(std::path::Path::new("/takes/take.wav"))
                .unwrap(),
            wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .unwrap();
        for n in 0..4 {
            writer.write_sample(n as f32 / 10.0).unwrap();
        }
        writer.finalize().unwrap();

        // A stale summary already sits beside the audio, from before whatever
        // made the real waveform worth asking to rebuild.
        let stale = file::PeakWriter::new(1).finish();
        file::store_peaks(
            &*memory,
            &state.track_files().peaks_path(recording_id).unwrap(),
            &stale,
        )
        .unwrap();

        let cache = Cache::default();
        let response = rebuild_peaks(&state, &cache, recording_id).await;
        assert!(response.rebuilt);
        assert_eq!(response.refusal, None);

        let stored = memory
            .read(&state.track_files().peaks_path(recording_id).unwrap())
            .unwrap();
        let rebuilt = file::Peaks::from_storage(&stored).unwrap();
        assert_ne!(
            rebuilt.to_storage().unwrap(),
            stale.to_storage().unwrap(),
            "the rebuild has to have actually replaced the stale summary"
        );

        assert!(
            cache
                .rebuilding_window(
                    &state.track_files(),
                    &crate::shared::Placement {
                        recording_id,
                        file: "take.wav".to_string(),
                        offset: 0,
                        len: 4,
                        recording: false,
                    },
                    64,
                    0,
                    1,
                )
                .await
                .is_none(),
            "a finished rebuild must not leave its progress behind, or the next \
             one could be mistaken for one already running"
        );
    }

    /// **A rebuild of a take whose file cannot even be opened as a WAV names
    /// that as the reason**, rather than the plain `false` a client once had
    /// to guess at.
    #[tokio::test]
    async fn a_rebuild_names_why_a_broken_takes_file_cannot_be_read() {
        use crate::storage::Storage;
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.finish_recording(recording_id, snippet_id, 4);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "broken.wav".to_string();
            recording.format = api::SampleFormat::Float32;
        }

        // A RIFF/WAVE header that never reaches a `fmt ` or `data` chunk --
        // the same shape `a_broken_takes_load_error_reads_the_same_on_every_attempt`
        // uses.
        memory
            .write(
                std::path::Path::new("/takes/broken.wav"),
                b"RIFF\x04\0\0\0WAVE",
            )
            .unwrap();

        let cache = Cache::default();
        let response = rebuild_peaks(&state, &cache, recording_id).await;
        assert!(!response.rebuilt);
        assert_eq!(response.refusal, Some(api::ActionRefusal::Failed));
    }

    /// **A check refuses a take that is still being written**, the same as a
    /// rebuild does.
    #[tokio::test]
    async fn a_check_refuses_a_take_still_recording() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, _snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();

        let response = check_recording(&state, recording_id).await;
        assert!(!response.checked, "still recording -- nothing to check yet");
        assert_eq!(response.refusal, Some(api::ActionRefusal::Recording));
    }

    /// **A check of a take whose file cannot even be opened as a WAV names
    /// that as the reason**, the same as a rebuild does.
    #[tokio::test]
    async fn a_check_names_why_a_broken_takes_file_cannot_be_read() {
        use crate::storage::Storage;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.finish_recording(recording_id, snippet_id, 4);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "broken.wav".to_string();
            recording.format = api::SampleFormat::Float32;
        }

        memory
            .write(
                std::path::Path::new("/takes/broken.wav"),
                b"RIFF\x04\0\0\0WAVE",
            )
            .unwrap();

        let response = check_recording(&state, recording_id).await;
        assert!(!response.checked);
        assert_eq!(response.refusal, Some(api::ActionRefusal::Unreadable));
    }

    /// **A check of a take whose file is simply not there at all names that
    /// as `Missing`, not `Unreadable`** -- the file being gone is a different
    /// fact from the file being there but broken, and only the first of
    /// those is fixed by restoring the take or removing it rather than by a
    /// repair.
    #[tokio::test]
    async fn a_check_names_a_missing_file_as_missing_not_unreadable() {
        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.finish_recording(recording_id, snippet_id, 4);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "gone.wav".to_string();
            recording.format = api::SampleFormat::Float32;
        }

        // Nothing ever wrote "gone.wav" -- this is what a file deleted, or
        // moved, out from under the desk looks like, rather than one that
        // exists and merely will not open.
        let response = check_recording(&state, recording_id).await;
        assert!(!response.checked);
        assert_eq!(response.refusal, Some(api::ActionRefusal::Missing));
    }

    /// **A take whose file is missing from disk is reported broken the
    /// moment its recording is looked at, without anyone trying to play,
    /// rebuild, check, or repair it first.** `RecordingUpdatedEvent::problem`
    /// (`recording_event`, its only caller) is what the browser reads to
    /// mark the lane; a live take, and MIDI, never carry one.
    #[tokio::test]
    async fn a_finished_takes_missing_file_is_reported_broken_without_trying_it() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.finish_recording(recording_id, snippet_id, 4);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "gone.wav".to_string();
        }

        let recording = state.recording(recording_id).unwrap();
        assert_eq!(
            recording_file_problem(&state, &recording),
            Some(api::ActionRefusal::Missing),
            "a finished take whose file is gone should be reported broken"
        );

        // Still being written: naturally has no file on disk yet, and that
        // is not this.
        let (live_id, _) = state
            .begin_recording(track_id, 1_000, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        let live = state.recording(live_id).unwrap();
        assert_eq!(
            recording_file_problem(&state, &live),
            None,
            "a take still being written is not 'missing'"
        );

        // MIDI names no WAV to be missing at all.
        let (midi_id, midi_snippet_id) = state
            .begin_recording(track_id, 2_000, 48_000, api::Signal::Midi, 1, 0)
            .unwrap();
        state.finish_recording(midi_id, midi_snippet_id, 0);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&midi_id).unwrap();
            recording.file = "also-gone.mid".to_string();
        }

        let midi = state.recording(midi_id).unwrap();
        assert_eq!(
            recording_file_problem(&state, &midi),
            None,
            "MIDI names no WAV, so it is never reported missing this way"
        );
    }

    /// **A synced recording is called what the Library lists it as**,
    /// whether a live take named after its strip, a recording with no name
    /// of its own or one moved into a folder.
    #[tokio::test]
    async fn a_synced_recording_is_named_as_the_library_lists_it() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (take, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.recordings().lock().get_mut(&take).unwrap().name = "Vocals".to_owned();
        state.name_recording(take, format!("20260921T052646-{take}-Vocals.wav"));
        state.finish_recording(take, snippet_id, 4);

        let found = api::RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 4,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };
        state.add_library_recording(found, &imported, 0);
        assert!(state.file_recording(found, "Drums", ""));

        let moved = api::RecordingId::random();
        state.add_library_recording(moved, &imported, 0);
        assert!(state.file_recording(moved, "Keep", "Chorus"));

        let listed = state.library_recordings();

        for id in [take, found, moved] {
            let recording = state.recording(id).unwrap();
            let api::StateEvent::RecordingUpdated(event) = recording_event(&state, &recording)
            else {
                panic!("a recording syncs as a recording");
            };
            let listing = listed.iter().find(|r| r.recording_id == id).unwrap();

            assert_eq!(event.name, listing.name, "{}", recording.file);
            assert_eq!(event.folder, listing.folder, "{}", recording.file);
        }
    }

    /// **A check names nothing for a recording that names no take**, the
    /// same as a rebuild does.
    #[tokio::test]
    async fn a_check_answers_nothing_for_an_unknown_recording() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let response = check_recording(&state, api::RecordingId::random()).await;
        assert!(!response.checked);
        assert_eq!(response.refusal, Some(api::ActionRefusal::Missing));
    }

    /// **A check on a take whose header wrapped or went stale finds the
    /// mismatch, and repair fixes it and updates the recording's own frame
    /// count** -- the whole path 47adc740's example (a 4.4 GB take whose
    /// header claimed ~109 MB) would go through, built small enough to run
    /// as an ordinary test.
    #[tokio::test]
    async fn a_check_finds_a_wrapped_header_and_repair_fixes_it() {
        use crate::storage::Storage;
        use crate::tracks::file;
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.finish_recording(recording_id, snippet_id, 50);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "wrapped.wav".to_string();
            recording.format = api::SampleFormat::Float32;
        }

        let spec = wav::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        };

        {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = wav::Writer::new(&mut cursor, spec).unwrap();
                for n in 0..100 {
                    writer.write_sample(n as f32 / 100.0).unwrap();
                }
                writer.finalize().unwrap();
            }

            let mut bytes = cursor.into_inner();
            let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
            bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

            memory
                .write(std::path::Path::new("/takes/wrapped.wav"), &bytes)
                .unwrap();
        }

        let checked = check_recording(&state, recording_id).await;
        assert!(checked.checked);
        assert_eq!(checked.refusal, None);
        assert!(checked.repairable, "{:?}", checked.issues);
        assert!(checked.needs_rewrite, "{:?}", checked.issues);
        assert!(
            checked.issues.contains(&api::FileIssue::HeaderLength {
                declared_frames: 1,
                actual_frames: 50,
            }),
            "{:?}",
            checked.issues
        );

        let cache = Cache::default();
        let repaired = repair_recording(&state, &cache, recording_id).await;
        assert_eq!(repaired.file, api::FileOutcome::Rewritten);
        assert_eq!(repaired.waveform, api::WaveformOutcome::Rebuilt);

        assert_eq!(
            state.recordings().lock().get(&recording_id).unwrap().frames,
            50,
            "the recorded frame count should follow the repaired file"
        );

        let reader = file::open_wav(&*memory, std::path::Path::new("/takes/wrapped.wav")).unwrap();
        assert_eq!(
            reader.header_mismatch(),
            None,
            "the file itself should read clean now"
        );
        assert_eq!(reader.duration(), 50);

        let after = check_recording(&state, recording_id).await;
        assert!(after.issues.is_empty(), "{:?}", after.issues);
    }

    /// **A `FrameCount` or `Peaks` issue on its own is fixed without
    /// rewriting the file** -- neither is a reason to touch a multi-GB take
    /// in place, or to ask for the destructive confirmation a header rewrite
    /// needs.
    #[tokio::test]
    async fn a_frame_count_and_peaks_issue_are_fixed_without_a_rewrite() {
        use crate::storage::Storage;
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        // A frame count that will disagree with the file once it exists.
        state.finish_recording(recording_id, snippet_id, 999);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "plain.wav".to_string();
            recording.format = api::SampleFormat::Float32;
        }

        let spec = wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        };

        {
            let handle = memory
                .create(std::path::Path::new("/takes/plain.wav"))
                .unwrap();
            let mut writer = wav::Writer::new(handle, spec).unwrap();
            for n in 0..40 {
                writer.write_sample(n as f32 / 10.0).unwrap();
            }
            writer.finalize().unwrap();
        }

        let checked = check_recording(&state, recording_id).await;
        assert!(checked.checked);
        assert_eq!(checked.refusal, None);
        assert!(!checked.needs_rewrite, "{:?}", checked.issues);
        assert!(checked.repairable, "{:?}", checked.issues);
        assert!(
            checked.issues.contains(&api::FileIssue::FrameCount {
                recorded_frames: 999,
                actual_frames: 40,
            }),
            "{:?}",
            checked.issues
        );
        assert!(
            checked.issues.contains(&api::FileIssue::Peaks),
            "{:?}",
            checked.issues
        );

        let cache = Cache::default();
        let repaired = repair_recording(&state, &cache, recording_id).await;
        assert_eq!(
            repaired.file,
            api::FileOutcome::Unchanged,
            "neither issue should have touched the file"
        );
        assert_eq!(repaired.waveform, api::WaveformOutcome::Rebuilt);

        assert_eq!(
            state.recordings().lock().get(&recording_id).unwrap().frames,
            40,
            "the stored frame count should now follow the file"
        );

        assert!(
            memory
                .read(&state.track_files().peaks_path(recording_id).unwrap())
                .is_ok(),
            "the waveform summary should have been built"
        );

        let after = check_recording(&state, recording_id).await;
        assert!(after.issues.is_empty(), "{:?}", after.issues);
    }

    /// **A header mismatch on a file that also carries something a rewrite
    /// would drop offers no ordinary rewrite, but a quantified preview of
    /// what an explicit one would discard** -- an extra chunk here stands in
    /// for an imported file's `LIST`/`bext`/`cue`, which this crate's own
    /// writer has nowhere to put back. Declining leaves the file untouched,
    /// a mismatched token is refused as stale, and the exact accepted token
    /// carries out the rewrite.
    #[tokio::test]
    async fn a_header_mismatch_with_an_unsupported_layout_offers_no_rewrite() {
        use crate::storage::Storage;
        use crate::tracks::file;
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.finish_recording(recording_id, snippet_id, 50);

        {
            let mut recordings = state.recordings().lock();
            let recording = recordings.get_mut(&recording_id).unwrap();
            recording.file = "extra.wav".to_string();
            recording.format = api::SampleFormat::Float32;
        }

        let spec = wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        };

        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = wav::Writer::new(&mut cursor, spec).unwrap();
            for n in 0..50 {
                writer.write_sample(n as f32 / 50.0).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();

        // Wrap the header, the same as the other fixture.
        let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
        bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

        // And splice in an extra chunk a rewrite could not carry through.
        let fmt_at = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
        let mut extra = b"LIST".to_vec();
        extra.extend_from_slice(&4u32.to_le_bytes());
        extra.extend_from_slice(b"INFO");
        bytes.splice(fmt_at..fmt_at, extra);

        memory
            .write(std::path::Path::new("/takes/extra.wav"), &bytes)
            .unwrap();

        // A summary that already covers the take, so `Peaks` cannot also be
        // the reason nothing is offered.
        let peaks = file::rebuild_peaks(
            &*memory,
            std::path::Path::new("/takes/extra.wav"),
            api::SampleFormat::Float32,
            |_, _, _, _| {},
        )
        .unwrap();
        file::store_peaks(
            &*memory,
            &state.track_files().peaks_path(recording_id).unwrap(),
            &peaks,
        )
        .unwrap();

        let checked = check_recording(&state, recording_id).await;
        assert!(checked.checked);
        assert_eq!(checked.refusal, None);
        assert!(!checked.needs_rewrite, "{:?}", checked.issues);
        assert!(
            !checked.repairable,
            "nothing here should be offered as fixable: {:?}",
            checked.issues
        );
        assert!(
            checked.issues.contains(&api::FileIssue::HeaderLength {
                declared_frames: 2,
                actual_frames: 50,
            }),
            "{:?}",
            checked.issues
        );

        let (items, discarded_bytes, token) = checked
            .issues
            .iter()
            .find_map(|issue| match issue {
                api::FileIssue::UnsupportedForRewrite {
                    items,
                    discarded_bytes,
                    token,
                } => Some((items.clone(), *discarded_bytes, *token)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no loss preview in {:?}", checked.issues));

        assert_eq!(
            items,
            vec![api::RepairLossItem::Chunk {
                id: "LIST".to_string(),
                kind: api::ChunkKind::Info,
                bytes: 12,
            }],
            "the quantified preview should name the spliced LIST chunk, never the header-length \
             mismatch above dressed up as the loss"
        );
        assert_eq!(discarded_bytes, 12);

        let cache = Cache::default();

        // Declining leaves the file untouched.
        let declined = repair_recording(&state, &cache, recording_id).await;
        assert_eq!(
            declined.file,
            api::FileOutcome::Unchanged,
            "an ordinary repair must not take the loss-accepting rewrite on its own"
        );

        // An unrelated or stale token is refused rather than silently
        // falling back to no rewrite.
        let stale = repair_recording_with_progress(
            &state,
            &cache,
            recording_id,
            Some(token.wrapping_add(1)),
            |_, _| {},
        )
        .await;
        assert_eq!(
            stale.file,
            api::FileOutcome::Refused(api::ActionRefusal::Stale),
            "a token that does not match the current preview must be refused as stale"
        );

        // The exact token the preview named is honored.
        let repaired =
            repair_recording_with_progress(&state, &cache, recording_id, Some(token), |_, _| {})
                .await;
        assert_eq!(repaired.file, api::FileOutcome::Rewritten);
        assert_eq!(repaired.accepted_loss_bytes, Some(12));

        let after = check_recording(&state, recording_id).await;
        assert!(
            after.issues.is_empty(),
            "the rewrite should have dropped the LIST chunk it warned about: {:?}",
            after.issues
        );
    }

    /// **A refusal keeps its words and a fault does not.** The downcast has to
    /// survive the context `render` and `take` are called through, which is
    /// what `anyhow`'s chain search is for and what this pins.
    #[test]
    fn a_refusal_is_quoted_back_and_a_fault_is_not() {
        use super::Refused;

        let unsupported = anyhow::Error::new(crate::tracks::export::MidiTakeUnsupported::new(
            "Drum notes",
        ))
        .context("Rendering a selection");

        assert!(matches!(
            Refused::of(api::SnippetId::new(7), &unsupported),
            Refused::Told(said) if said == "Drum notes: MIDI takes cannot be exported as WAV"
        ));

        assert!(matches!(
            Refused::of(
                api::SnippetId::new(7),
                &anyhow::anyhow!("Reading a private take path"),
            ),
            Refused::Hidden
        ));
    }

    #[tokio::test]
    async fn live_peaks_keep_frame_coordinates_after_decimation() {
        use crate::shared::Shared;
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.extend_peaks(snippet_id, 64, 2, &[-0.1; 16], &[0.1; 16]);

        // The writer republishes the complete finest level when it decimates.
        let min = [-0.1, -0.2, -0.3, -0.4, -0.5, -0.6, -0.7, -0.8];
        let max = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8];
        state.extend_peaks(snippet_id, 128, 2, &min, &max);
        let cache = Cache::default();

        for (bucket, from, to, first, end) in [
            (64, 0, 8, 0, 4),
            (64, 5, 7, 2, 4),
            (64, 5, 0, 2, 4),
            (128, 1, 3, 1, 3),
        ] {
            let answer = super::snippet_peaks(
                &state,
                &cache,
                &api::SnippetPeaksRequest {
                    snippet_id,
                    recording_id,
                    part: 0,
                    offset: 0,
                    len: 512,
                    bucket,
                    from,
                    to,
                },
            )
            .await;

            assert!(answer.answered);
            assert_eq!(answer.bucket, 128);
            assert_eq!(answer.channels, 2);
            assert_eq!(answer.first, first as u32);
            assert_eq!(answer.origin, first as u64 * 128);
            assert_eq!(answer.min, min[first * 2..end * 2]);
            assert_eq!(answer.max, max[first * 2..end * 2]);
        }
    }

    /// **A take being recorded still answers past its first real decimation.**
    /// `live_peaks_keep_frame_coordinates_after_decimation` above proves the
    /// arithmetic with a hand-built jump straight to a decimated bucket; this
    /// drives an actual [`PeakWriter`] across [`crate::tracks::file::LIVE_MAX_BUCKETS`]
    /// the way `tracks::store`'s capture loop does -- shape/closed/since and a
    /// republish on every bucket change -- so a bug that only shows up once a
    /// take has genuinely crossed the boundary, rather than one visible in a
    /// fixture assembled at the far side of it, has somewhere to happen.
    #[tokio::test]
    async fn a_recording_take_still_answers_past_its_first_decimation() {
        use crate::shared::Shared;
        use crate::tracks::file::{LIVE_MAX_BUCKETS, PEAK_BUCKET, PeakWriter};
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();

        let mut writer = PeakWriter::new(1);
        let mut published_bucket = 0u32;
        let mut published = 0usize;

        const CHUNK: usize = 65_536;
        let boundary = u64::from(LIVE_MAX_BUCKETS as u32) * u64::from(PEAK_BUCKET);
        let target = boundary + CHUNK as u64 * 4;

        let mut block = vec![0.0f32; CHUNK];
        let mut frame = 0u64;

        while frame < target {
            for (i, sample) in block.iter_mut().enumerate() {
                let f = frame + i as u64;
                *sample = ((f % 2_000) as f32 / 1_000.0) - 1.0;
            }

            writer.push(&block);
            frame += CHUNK as u64;

            let (bucket, channels) = writer.shape();

            if bucket != published_bucket {
                published_bucket = bucket;
                published = 0;
            }

            let closed = writer.closed();

            if closed > published {
                let (min, max) = writer.since(published);
                state.extend_peaks(snippet_id, bucket, channels, min, max);
                published = closed;
            }
        }

        assert_eq!(
            published_bucket, 128,
            "the run was not long enough to have decimated even once"
        );

        let cache = Cache::default();
        let want = PEAK_BUCKET;
        let from = (boundary / u64::from(want)) as u32 + 10;
        let to = from + 20;

        let answer = super::snippet_peaks(
            &state,
            &cache,
            &api::SnippetPeaksRequest {
                snippet_id,
                recording_id,
                part: 0,
                offset: 0,
                len: frame,
                bucket: want,
                from,
                to,
            },
        )
        .await;

        assert!(answer.answered, "the desk found nothing to read at all");
        assert!(
            !answer.min.is_empty(),
            "a take that crossed its first decimation while it was still recording \
             answers past that point with nothing, which draws flat and never \
             redraws"
        );
    }

    /// **A recording take still answers a zoomed-out, panned-to-the-edge ask,
    /// past its first real decimation.** The report this guards was filed
    /// after "I had moved the tracks view and possibly zoomed and moved the
    /// viewport" during a long recording -- a request shape neither
    /// `a_recording_take_still_answers_past_its_first_decimation` above (which
    /// only ever asks in the recording's own finest bucket, from the start)
    /// nor `live_peaks_keep_frame_coordinates_after_decimation` (a fixture,
    /// not a real decimation) covers: a coarser requested bucket than the
    /// live writer's own, and a `from` that does not start at zero.
    #[tokio::test]
    async fn a_recording_take_still_answers_a_zoom_and_pan_past_its_first_decimation() {
        use crate::shared::Shared;
        use crate::tracks::file::{LIVE_MAX_BUCKETS, PEAK_BUCKET, PeakWriter};
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();

        let mut writer = PeakWriter::new(1);
        let mut published_bucket = 0u32;
        let mut published = 0usize;

        const CHUNK: usize = 65_536;
        let boundary = u64::from(LIVE_MAX_BUCKETS as u32) * u64::from(PEAK_BUCKET);
        let target = boundary + CHUNK as u64 * 20;

        let mut block = vec![0.0f32; CHUNK];
        let mut frame = 0u64;

        while frame < target {
            for (i, sample) in block.iter_mut().enumerate() {
                let f = frame + i as u64;
                *sample = ((f % 2_000) as f32 / 1_000.0) - 1.0;
            }

            writer.push(&block);
            frame += CHUNK as u64;

            let (bucket, channels) = writer.shape();

            if bucket != published_bucket {
                published_bucket = bucket;
                published = 0;
            }

            let closed = writer.closed();

            if closed > published {
                let (min, max) = writer.since(published);
                state.extend_peaks(snippet_id, bucket, channels, min, max);
                published = closed;
            }
        }

        assert_eq!(
            published_bucket, 128,
            "the run was not long enough to have decimated even once"
        );

        let cache = Cache::default();

        // Zoomed out four times past the take's own 128-frame bucket, panned
        // to the last ten seconds of the recording -- the shape a lane asks
        // in once someone zooms out and follows the live edge.
        let want = PEAK_BUCKET * 8;
        let recent_frames = 48_000 * 10;
        let to = (frame / u64::from(want)) as u32;
        let from = to.saturating_sub((recent_frames / u64::from(want)) as u32);

        let answer = super::snippet_peaks(
            &state,
            &cache,
            &api::SnippetPeaksRequest {
                snippet_id,
                recording_id,
                part: 0,
                offset: 0,
                len: frame,
                bucket: want,
                from,
                to,
            },
        )
        .await;

        assert!(answer.answered, "the desk found nothing to read at all");
        assert!(
            !answer.min.is_empty(),
            "a zoomed-out, panned-to-the-edge ask past the take's first decimation \
             answers with nothing, though the window it asked for was already \
             recorded -- that is the waveform going blank on a zoom or pan"
        );
    }

    /// **A recording take still answers past its SECOND real decimation.**
    /// Every prior regression test on this card -- this file's other two and
    /// `crates/web`'s client-side pair -- crosses exactly one bucket change
    /// and stops there. This desk's own removed takes
    /// (`20260910T171314-Xhrth4BYiTM`, three hours long, five decimations
    /// deep by the time it was closed) went well past that, so this drives
    /// the writer through two republishes in a row -- 64 to 128 to 256 -- and
    /// asks past the second one, to see whether the shape/closed/since
    /// republish protocol survives being run more than once.
    #[tokio::test]
    async fn a_recording_take_still_answers_past_its_second_real_decimation() {
        use crate::shared::Shared;
        use crate::tracks::file::{LIVE_MAX_BUCKETS, PEAK_BUCKET, PeakWriter};
        use crate::tracks::peaks::Cache;

        let config = crate::config::Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();

        let mut writer = PeakWriter::new(1);
        let mut published_bucket = 0u32;
        let mut published = 0usize;

        const CHUNK: usize = 65_536;
        let first_boundary = u64::from(LIVE_MAX_BUCKETS as u32) * u64::from(PEAK_BUCKET);
        let second_boundary = first_boundary + u64::from(LIVE_MAX_BUCKETS as u32) * 128;
        let target = second_boundary + CHUNK as u64 * 4;

        let mut block = vec![0.0f32; CHUNK];
        let mut frame = 0u64;

        while frame < target {
            for (i, sample) in block.iter_mut().enumerate() {
                let f = frame + i as u64;
                *sample = ((f % 2_000) as f32 / 1_000.0) - 1.0;
            }

            writer.push(&block);
            frame += CHUNK as u64;

            let (bucket, channels) = writer.shape();

            if bucket != published_bucket {
                published_bucket = bucket;
                published = 0;
            }

            let closed = writer.closed();

            if closed > published {
                let (min, max) = writer.since(published);
                state.extend_peaks(snippet_id, bucket, channels, min, max);
                published = closed;
            }
        }

        assert_eq!(
            published_bucket, 256,
            "the run was not long enough to have decimated twice"
        );

        let cache = Cache::default();
        let want = PEAK_BUCKET;
        let from = (second_boundary / u64::from(want)) as u32 + 10;
        let to = from + 20;

        let answer = super::snippet_peaks(
            &state,
            &cache,
            &api::SnippetPeaksRequest {
                snippet_id,
                recording_id,
                part: 0,
                offset: 0,
                len: frame,
                bucket: want,
                from,
                to,
            },
        )
        .await;

        assert!(answer.answered, "the desk found nothing to read at all");
        assert!(
            !answer.min.is_empty(),
            "a take that crossed its SECOND decimation while it was still \
             recording answers past that point with nothing, which draws flat \
             and never redraws -- exactly what a long recording that has \
             decimated more than once would show"
        );
    }

    /// **One unquotable fault makes the whole answer generic.** A list that
    /// names two items and silently omits a third reads as a complete account
    /// of what went wrong, and is not one.
    #[test]
    fn an_answer_is_every_reason_or_none_of_them() {
        use super::Refused;

        assert_eq!(Refused::answer(&[]), None);

        assert_eq!(
            Refused::answer(&[Refused::Told(String::from("a: not WAV"))]),
            Some(String::from("a: not WAV"))
        );

        assert_eq!(
            Refused::answer(&[
                Refused::Told(String::from("a: not WAV")),
                Refused::Told(String::from("b: not WAV")),
            ]),
            Some(String::from("a: not WAV\nb: not WAV"))
        );

        assert_eq!(
            Refused::answer(&[Refused::Told(String::from("a: not WAV")), Refused::Hidden]),
            None
        );
    }

    /// **An unnamed refusal still says what it is about.** `MidiTakeUnsupported`
    /// carries the name so that one refusal out of several is identifiable, and
    /// a lane nobody has named must not answer with a bare colon.
    #[test]
    fn a_nameless_refusal_reads_as_a_sentence() {
        assert_eq!(
            crate::tracks::export::MidiTakeUnsupported::new("").to_string(),
            "MIDI takes cannot be exported as WAV"
        );

        assert_eq!(
            crate::tracks::export::MidiTakeUnsupported::new("Lead").to_string(),
            "Lead: MIDI takes cannot be exported as WAV"
        );
    }

    /// **A MIDI take answers with its notes, an edit changes them on the disk,
    /// and one step of the history puts them back.**
    ///
    /// The three are one test because each is only meaningful against the
    /// others: an edit nobody can read back proves nothing, and an undo is only
    /// an undo if the next read says so.
    #[tokio::test]
    async fn a_midi_take_answers_its_notes_and_takes_an_edit() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::midi;

        const RATE: u32 = 48_000;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane to put it on");

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, RATE, api::Signal::Midi, 1, 0)
            .expect("a take on the lane");

        let stem = crate::tracks::file::stem(0, recording_id);
        state.name_recording(recording_id, midi::name(&stem));

        let path = midi::path(std::path::Path::new(DIRECTORY), &stem);
        let mut writer = midi::create(&*memory, &path, RATE).expect("a take to write");

        writer.push(0, 2, &[0x90, 60, 100]).expect("a strike");
        writer.push(240, 2, &[0x80, 60, 0]).expect("a release");
        writer.finalize().expect("a take to finish");

        state.extend_take(recording_id, snippet_id, 480, false);

        let ask = || api::SnippetNotesRequest {
            snippet_id,
            part: 0,
            recording_id,
            offset: 0,
            len: 480,
            from: 0,
            to: 480,
        };

        let answer = super::snippet_notes(&state, &ask()).await;

        assert!(answer.answered, "the desk read the take");
        assert_eq!(
            answer.notes,
            [api::Note {
                at: 0,
                len: 240,
                channel: 0,
                note: 60,
                velocity: 100
            }]
        );

        let was = answer.notes;

        let moved = api::Note {
            at: 120,
            len: 120,
            channel: 0,
            note: 64,
            velocity: 40,
        };

        let taken = super::edit_notes(
            &state,
            &api::EditNotesRequest {
                snippet_id,
                part: 0,
                remove: was.clone(),
                add: vec![moved],
            },
        )
        .await;

        assert!(taken.taken, "the edit was taken");

        let after = super::snippet_notes(&state, &ask()).await;
        assert_eq!(after.notes, [moved], "the take says what the edit made it");

        assert!(state.undo().await, "there was a step to take back");

        let back = super::snippet_notes(&state, &ask()).await;
        assert_eq!(back.notes, was, "and the note is where it started");

        assert!(state.redo().await, "and a step to take forward again");

        let again = super::snippet_notes(&state, &ask()).await;
        assert_eq!(again.notes, [moved]);

        assert!(state.undo().await);
        assert!(!state.undo().await, "there is only one step to take back");

        let once = super::snippet_notes(&state, &ask()).await;

        assert_eq!(
            once.notes, was,
            "a second press of undo applied the step a second time, so the notes \
             it puts back went in twice"
        );
    }

    /// **A razor cut leaves one physical note reachable from two parts, and an
    /// edit made through the part that owns its onset is the same edit read
    /// back through the part that only carries its continuation.**
    ///
    /// A cut keeps both halves on the same recording, so nothing needs to be
    /// told to follow the moved onset across the seam - the tail's read is not
    /// a cached copy of the note, it is the same file asked about a second
    /// stretch. This is what the browser's two drawn elements coming back
    /// equal after a quantize actually rests on; asserted here without a
    /// browser, and without the timing a `SnippetNotesRequest`'s own cache
    /// invalidation depends on.
    #[tokio::test]
    async fn a_razor_cuts_continuation_reads_back_the_owning_parts_edit() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::midi;

        const RATE: u32 = 48_000;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, RATE, api::Signal::Midi, 1, 0)
            .expect("a take on the lane");

        let stem = crate::tracks::file::stem(0, recording_id);
        state.name_recording(recording_id, midi::name(&stem));

        let path = midi::path(std::path::Path::new(DIRECTORY), &stem);
        let mut writer = midi::create(&*memory, &path, RATE).expect("a take to write");

        // A note that starts before the cut at 240 and ends after it: the
        // razor-cut note the head owns and the tail only carries a
        // continuation of.
        writer.push(120, 2, &[0x90, 60, 100]).expect("a strike");
        writer.push(360, 2, &[0x80, 60, 0]).expect("a release");
        writer.finalize().expect("a take to finish");

        state.extend_take(recording_id, snippet_id, 480, false);

        let tail_id = state
            .cut_snippet(snippet_id, 240)
            .expect("a cut through the middle of the note");

        let head_ask = api::SnippetNotesRequest {
            snippet_id,
            part: 0,
            recording_id,
            offset: 0,
            len: 240,
            from: 0,
            to: 240,
        };
        let tail_ask = api::SnippetNotesRequest {
            snippet_id: tail_id,
            part: 0,
            recording_id,
            offset: 240,
            len: 240,
            from: 240,
            to: 480,
        };

        let original = api::Note {
            at: 120,
            len: 240,
            channel: 0,
            note: 60,
            velocity: 100,
        };

        assert_eq!(
            super::snippet_notes(&state, &head_ask).await.notes,
            [original],
            "the head owns the note before the cut"
        );
        assert_eq!(
            super::snippet_notes(&state, &tail_ask).await.notes,
            [original],
            "the tail reads the same note as a continuation"
        );

        let moved = api::Note { at: 80, ..original };

        let taken = super::edit_notes(
            &state,
            &api::EditNotesRequest {
                snippet_id,
                part: 0,
                remove: vec![original],
                add: vec![moved],
            },
        )
        .await;

        assert!(taken.taken, "the head's edit was taken");

        assert_eq!(
            super::snippet_notes(&state, &head_ask).await.notes,
            [moved],
            "the head reads its own edit back"
        );
        assert_eq!(
            super::snippet_notes(&state, &tail_ask).await.notes,
            [moved],
            "the tail's continuation followed the owning edit rather than \
             reading back a stale second note"
        );

        assert!(state.undo().await, "one accepted edit is one undo step");

        assert_eq!(
            super::snippet_notes(&state, &tail_ask).await.notes,
            [original],
            "undo restores the one physical note on both sides of the cut"
        );
    }

    /// **A take drawn on an empty lane is a MIDI take the roll can write into,
    /// and one press of undo takes it off again.**
    ///
    /// Driven through the handler because the file and the row are two halves
    /// of one answer: a recording naming a `.lmid` that was never written reads
    /// as an empty take and refuses every edit, which is the failure this is
    /// here to catch.
    #[tokio::test]
    async fn a_drawn_take_is_empty_writable_and_one_step_back() {
        use crate::shared::Shared;
        use crate::storage::Memory;

        const DIRECTORY: &str = "/takes";
        const LEN: u64 = 48_000;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");

        let answer = super::draw_take(
            &state,
            &api::DrawTakeRequest {
                track_id,
                at: 96_000,
                len: LEN,
                notes: Vec::new(),
            },
        )
        .await;

        assert!(answer.taken, "the lane took the drawn take");

        let (snippet_id, recording_id, at, len) = {
            let tracks = state.tracks().lock();
            let track = tracks.get(&track_id).expect("the lane");
            let snippet = track.snippets.values().next().expect("the drawn take");

            (
                snippet.id,
                snippet.recording_id(),
                snippet.at,
                snippet.len(),
            )
        };

        assert_eq!((at, len), (96_000, LEN), "the take is where it was drawn");

        {
            let recordings = state.recordings().lock();
            let recording = recordings.get(&recording_id).expect("the recording");

            assert!(recording.signal.is_midi(), "a drawn take plays MIDI");
            assert_eq!(recording.frames, LEN);
            assert_ne!(recording.rate, 0, "a take counted in frames of nothing");
        }

        let ask = || api::SnippetNotesRequest {
            snippet_id,
            part: 0,
            recording_id,
            offset: 0,
            len: LEN,
            from: 0,
            to: LEN,
        };

        let empty = super::snippet_notes(&state, &ask()).await;

        assert!(empty.answered, "the desk read the file it just wrote");
        assert!(
            empty.notes.is_empty(),
            "a drawn take starts with nothing in it"
        );

        let note = api::Note {
            at: 240,
            len: 480,
            channel: 0,
            note: 60,
            velocity: 100,
        };

        let taken = super::edit_notes(
            &state,
            &api::EditNotesRequest {
                snippet_id,
                part: 0,
                remove: Vec::new(),
                add: vec![note],
            },
        )
        .await;

        assert!(taken.taken, "a note was drawn into it");
        assert_eq!(super::snippet_notes(&state, &ask()).await.notes, [note]);

        assert!(state.undo().await, "the note goes back first");
        assert!(super::snippet_notes(&state, &ask()).await.notes.is_empty());

        assert!(state.undo().await, "and then the take itself");

        assert!(
            state
                .tracks()
                .lock()
                .get(&track_id)
                .expect("the lane")
                .snippets
                .is_empty(),
            "one press of undo left the drawn take on the lane"
        );

        assert!(state.redo().await, "and it comes back");

        assert_eq!(
            state
                .tracks()
                .lock()
                .get(&track_id)
                .expect("the lane")
                .snippets
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn an_empty_editor_draws_a_take_and_its_first_note_as_one_step() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("a desk");
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));
        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");
        let note = api::Note {
            at: 0,
            len: 12_000,
            channel: 0,
            note: 60,
            velocity: 96,
        };
        let mut request = api::DrawTakeRequest {
            track_id,
            at: 48_000,
            len: note.len,
            notes: vec![note],
        };
        assert!(super::draw_take(&state, &request).await.taken);
        let (snippet_id, recording_id) = {
            let tracks = state.tracks().lock();
            let snippet = tracks
                .get(&track_id)
                .unwrap()
                .snippets
                .values()
                .next()
                .unwrap();
            (snippet.id, snippet.recording_id())
        };
        let response = super::snippet_notes(
            &state,
            &api::SnippetNotesRequest {
                snippet_id,
                part: 0,
                recording_id,
                offset: 0,
                len: note.len,
                from: 0,
                to: note.len,
            },
        )
        .await;
        assert!(response.answered);
        assert_eq!(response.notes, [note]);
        assert!(state.undo().await);
        assert!(
            state
                .tracks()
                .lock()
                .get(&track_id)
                .unwrap()
                .snippets
                .is_empty()
        );
        request.notes[0].at = request.len;
        assert!(
            !super::draw_take(&state, &request).await.taken,
            "an invisible first note is refused"
        );
        assert!(
            state
                .tracks()
                .lock()
                .get(&track_id)
                .unwrap()
                .snippets
                .is_empty()
        );
    }

    /// **A take that is still being recorded refuses an edit, and the answer
    /// says so.** The disk side is appending to that file every pass and a
    /// rewrite under it is lost at the next flush.
    ///
    /// Asked through the handler rather than through `edit_notes` itself,
    /// because that is where the answer used to be dropped: the state layer
    /// has always returned `false` here and the reply was `Empty` either way,
    /// so an editor could not tell this from a change it could read back.
    #[tokio::test]
    async fn a_rolling_midi_take_refuses_an_edit() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::midi;

        const RATE: u32 = 48_000;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, RATE, api::Signal::Midi, 1, 0)
            .expect("a take");

        let stem = crate::tracks::file::stem(0, recording_id);
        state.name_recording(recording_id, midi::name(&stem));
        state.extend_take(recording_id, snippet_id, 480, true);

        let request = api::EditNotesRequest {
            snippet_id,
            part: 0,
            remove: Vec::new(),
            add: vec![api::Note {
                at: 0,
                len: 10,
                channel: 0,
                note: 60,
                velocity: 100,
            }],
        };

        let answer = super::edit_notes(&state, &request).await;

        assert!(!answer.taken, "the take is still being written");
    }

    /// **A waveform answers about the stretch that was asked for, not the one
    /// the desk happens to be holding.**
    #[tokio::test]
    async fn a_waveform_answers_about_the_stretch_that_was_asked_for() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::file::{self, PeakWriter};
        use crate::tracks::peaks::Cache;

        const RATE: u64 = 44_100;
        const BUCKET: u32 = 64;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let mut writer = PeakWriter::new(1);

        for frame in 0..RATE {
            let ramp = ((frame % 2_000) as f32 / 1_000.0) - 1.0;
            writer.push(&[ramp]);
        }

        let peaks = writer.finish();

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane to put it on");

        let recording_id = api::RecordingId::random();
        let started = 0;

        let imported = crate::tracks::import::Imported {
            rate: RATE as u32,
            channels: 1,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
            format: api::SampleFormat::Float32,
            frames: RATE,
        };

        let snippet_id = state
            .import_recording(recording_id, track_id, 0, &imported, started)
            .expect("a take on the lane");

        file::store_peaks(
            &*memory,
            &state.track_files().peaks_path(recording_id).unwrap(),
            &peaks,
        )
        .expect("a summary on the disk");

        let short = 6_400u64;
        state.resize_snippet(snippet_id, 0, 0, 0, short);

        let grown = 12_800u64;

        let request = api::SnippetPeaksRequest {
            snippet_id,
            part: 0,
            recording_id,
            offset: 0,
            len: grown,
            from: 0,
            to: (grown / u64::from(BUCKET)) as u32,
            bucket: BUCKET,
        };

        let cache = Cache::default();
        let answer = super::snippet_peaks(&state, &cache, &request).await;

        let covered = answer.origin + answer.min.len() as u64 * u64::from(answer.bucket.max(1));

        assert!(
            covered >= grown,
            "the lane asked about {grown} frames and was answered {covered}, which \
             is the take as the desk still had it -- so the drawing it makes has \
             no points across the stretch it was resized into"
        );

        assert!(
            answer.answered,
            "the desk read the summary and did not say it had answered"
        );
    }

    /// **A well-formed ask made before the tracks directory is set says it was
    /// not answered.** It carries no samples, which is also what a take that is
    /// silent over the stretch answers with - so the samples cannot tell the two
    /// apart and `answered` is what does. That ambiguity is D2's chain, and
    /// `Tracks::resolved` (see `web/src/components/tracks.rs`) reads this field
    /// rather than guessing from an empty window.
    #[tokio::test]
    async fn an_ask_made_before_the_directory_is_set_answers_empty_not_broken() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::file::{self, PeakWriter};
        use crate::tracks::peaks::Cache;

        const RATE: u64 = 44_100;
        const BUCKET: u32 = 64;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let mut writer = PeakWriter::new(1);

        for frame in 0..RATE {
            let ramp = ((frame % 2_000) as f32 / 1_000.0) - 1.0;
            writer.push(&[ramp]);
        }

        let peaks = writer.finish();

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane to put it on");

        let recording_id = api::RecordingId::random();
        let started = 0;

        let imported = crate::tracks::import::Imported {
            rate: RATE as u32,
            channels: 1,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
            format: api::SampleFormat::Float32,
            frames: RATE,
        };

        let snippet_id = state
            .import_recording(recording_id, track_id, 0, &imported, started)
            .expect("a take on the lane");

        file::store_peaks(
            &*memory,
            &state.track_files().peaks_path(recording_id).unwrap(),
            &peaks,
        )
        .expect("a summary on the disk");

        // The database's own tracks and recordings are read before the
        // config that names their directory finishes loading -- this is
        // that window, made durable rather than raced for.
        state.set_tracks_directory(std::path::PathBuf::new());

        let request = api::SnippetPeaksRequest {
            snippet_id,
            part: 0,
            recording_id,
            offset: 0,
            len: RATE,
            from: 0,
            to: (RATE / u64::from(BUCKET)) as u32,
            bucket: BUCKET,
        };

        let cache = Cache::default();
        let answer = super::snippet_peaks(&state, &cache, &request).await;

        assert!(
            answer.min.is_empty() && answer.max.is_empty(),
            "a directory-less ask answered with data from somewhere"
        );

        assert!(
            !answer.answered,
            "the desk had no directory to read from and said it had answered, \
             which is the whole of D2's chain: a lane takes that for the take's \
             own answer, draws flat, and never asks again"
        );

        assert_eq!(
            answer.bucket, BUCKET,
            "the answer still names the bucket it was asked at"
        );
    }

    /// **The Library's Player, opening the active recording by identity, reads
    /// the same growing memory peaks a take of it does -- not a snapshot off
    /// disk.** `PlayerItem::Recording` in `crates/web` has no snippet id in
    /// hand and asks with `SnippetId::EMPTY` (see `player_waveform.rs`); this
    /// pins that the desk resolves that ask back to the still-writing snippet
    /// by `recording_id` rather than falling to [`super::snippet_peaks`]'s
    /// disk branch, which would answer with whatever the file holds so far
    /// and would build a waveform summary for audio that has not finished
    /// being recorded.
    #[tokio::test]
    async fn the_library_player_reads_live_peaks_for_a_recording_still_being_written() {
        use crate::shared::Shared;
        use crate::storage::{Memory, Storage};
        use crate::tracks::peaks::Cache;
        use crate::tracks::{file, wav};

        const DIRECTORY: &str = "/takes";
        const BUCKET: u32 = 64;

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_string());

        // The Library can open this item while it is still being recorded:
        // it is not withheld until the recording finishes.
        let recording = state
            .recording(recording_id)
            .expect("the Library can open the active item");
        assert!(!recording.file.is_empty());
        assert!(!recording.removed);

        // What has actually reached the disk so far: a short, quiet fragment
        // -- standing in for the sliver a live WAV writer has flushed by the
        // time somebody opens the Library while the take is still running.
        let spec = wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        };
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = wav::Writer::new(&mut cursor, spec).unwrap();
            for _ in 0..256 {
                writer.write_sample(0.01f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        memory
            .write(
                &file::wav_path(std::path::Path::new(DIRECTORY), "take"),
                &cursor.into_inner(),
            )
            .unwrap();

        // What the audio pass has actually captured, well past that sliver,
        // and at a loud, distinctive amplitude no quiet disk fragment could
        // be mistaken for.
        let min = [-0.9f32; 8];
        let max = [0.9f32; 8];
        state.extend_peaks(snippet_id, BUCKET, 1, &min, &max);

        let summary = state.track_files().peaks_path(recording_id).unwrap();
        assert!(
            !memory.exists(&summary),
            "no summary has been asked for yet, so none should exist"
        );

        let cache = Cache::default();
        let frames = 512u64;

        let by_snippet = super::snippet_peaks(
            &state,
            &cache,
            &api::SnippetPeaksRequest {
                snippet_id,
                recording_id,
                part: 0,
                offset: 0,
                len: frames,
                bucket: BUCKET,
                from: 0,
                to: 8,
            },
        )
        .await;

        assert_eq!(
            by_snippet.max, max,
            "a take of the active recording reads the live memory peaks"
        );

        // The same recording, asked the way `PlayerItem::Recording` asks it:
        // no snippet id, the recording id alone.
        let by_recording = super::snippet_peaks(
            &state,
            &cache,
            &api::SnippetPeaksRequest {
                snippet_id: api::SnippetId::EMPTY,
                recording_id,
                part: 0,
                offset: 0,
                len: frames,
                bucket: BUCKET,
                from: 0,
                to: 8,
            },
        )
        .await;

        assert_eq!(
            by_recording.max, max,
            "the Library's Player, opening the same active recording by identity \
             alone, answered with something other than the live peaks a take of \
             it sees -- it read the quiet fragment on disk instead of the loud \
             audio the pass has actually captured"
        );

        assert!(
            !memory.exists(&summary),
            "answering a live request built a waveform summary for a recording \
             that has not finished being written"
        );
    }

    /// **Both parts of a crossfade answer with their own waveform.**
    #[tokio::test]
    async fn both_parts_of_a_crossfade_answer_with_their_own_waveform() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::file::{self, PeakWriter};
        use crate::tracks::peaks::Cache;

        const RATE: u64 = 44_100;
        const BUCKET: u32 = 64;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane to put it on");

        let imported = crate::tracks::import::Imported {
            rate: RATE as u32,
            channels: 1,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
            format: api::SampleFormat::Float32,
            frames: RATE,
        };

        let mut takes = Vec::new();

        for (index, at) in [(0u64, 0u64), (1, RATE / 2)] {
            let mut writer = PeakWriter::new(1);

            for frame in 0..RATE {
                let value = match index {
                    0 => ((frame % 2_000) as f32 / 1_000.0) - 1.0,
                    _ => 0.5,
                };

                writer.push(&[value]);
            }

            let recording_id = api::RecordingId::random();
            let started = index;

            let snippet_id = state
                .import_recording(recording_id, track_id, at, &imported, started)
                .expect("a take on the lane");

            file::store_peaks(
                &*memory,
                &state.track_files().peaks_path(recording_id).unwrap(),
                &writer.finish(),
            )
            .expect("a summary on the disk");

            takes.push(snippet_id);
        }

        let joined = state
            .join_snippets(takes[1], takes[0], api::FadeShape::default())
            .expect("the two takes joined");

        let parts = {
            let tracks = state.tracks().lock();
            let snippet = tracks
                .values()
                .find_map(|t| t.snippets.get(&joined))
                .expect("the joined take");

            snippet.parts.clone()
        };

        assert_eq!(parts.len(), 2, "the join did not make a take of two parts");

        let cache = Cache::default();

        for (at, part) in parts.iter().enumerate() {
            let request = api::SnippetPeaksRequest {
                snippet_id: joined,
                part: at as u32,
                recording_id: part.recording_id,
                offset: part.offset,
                len: part.len,
                from: 0,
                to: (part.len / u64::from(BUCKET)) as u32,
                bucket: BUCKET,
            };

            let answer = super::snippet_peaks(&state, &cache, &request).await;

            assert!(
                !answer.min.is_empty() && answer.channels > 0,
                "part {at} of the crossfade was answered with nothing, which is \
                 the solid line the lane draws for a take it has no peaks for"
            );
        }

        let beyond = parts.last().expect("a part to name a recording");

        let request = api::SnippetPeaksRequest {
            snippet_id: joined,
            part: parts.len() as u32,
            recording_id: beyond.recording_id,
            offset: beyond.offset,
            len: beyond.len,
            from: 0,
            to: (beyond.len / u64::from(BUCKET)) as u32,
            bucket: BUCKET,
        };

        let answer = super::snippet_peaks(&state, &cache, &request).await;

        assert!(
            answer.channels > 0 && !answer.min.is_empty(),
            "a part the desk has not applied yet answered empty, which draws flat"
        );
    }

    /// The export query is two repeated keys, and **that is the whole reason it
    /// is parsed by hand.**
    #[test]
    fn an_export_names_every_track_and_take_asked_for() {
        let a = api::TrackId::new(1);
        let b = api::TrackId::new(2);
        let s = api::SnippetId::new(3);

        let query = format!("track={a}&track={b}&snippet={s}");
        let export = Export::parse(Some(&query));

        assert_eq!(export.tracks, vec![a, b]);
        assert_eq!(export.snippets, vec![s]);
        assert!(!export.is_empty());
    }

    /// Nothing named is nothing to save, and is answered as such rather than as
    /// "everything" — which would make a stray link a bounce of the whole
    /// session.
    #[test]
    fn an_export_naming_nothing_is_empty() {
        assert!(Export::parse(None).is_empty());
        assert!(Export::parse(Some("")).is_empty());
        assert!(Export::parse(Some("track=")).is_empty());
        assert!(Export::parse(Some("nonsense")).is_empty());

        let id = api::TrackId::new(7);
        let export = Export::parse(Some(&format!("track=!!!&track={id}")));
        assert_eq!(export.tracks, vec![id]);
    }
}
