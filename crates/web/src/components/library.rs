//! **Every recording the desk holds**, browsed apart from the takes laid on
//! the timeline: several takes can share one recording after a split, so the
//! timeline's own list is never the complete one.
//!
//! Loaded on open or refresh. File history is requested when needed;
//! playback and operation failures share the desk's live feedback.

use crate::class;
use crate::components::SelectionBar;
use crate::components::library_removal::Going;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::RecordingId;
use sockel::{Align, Gap, Justify, cluster, stack};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{DragEvent, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::folders::{
    EXPLORER_VERSION, ExplorerNav, ExplorerSearchChoice, ExplorerSearchContent, ExplorerState,
    Folder, FolderEditor, FolderMenu, Selection, carried, explorer_child_label, explorer_children,
    explorer_key, folder_names, landing, nearest_folder, parent_folder, uncarried,
    valid_folder_name,
};
use crate::components::library_activity::{ImportActivity, operation_label, outcome_text};
use crate::components::library_import::LibraryImport;
use crate::components::library_names::{
    folder_name_refusal, folder_refusal, library_refusal, name_refusal, recording_name,
    sibling_folder,
};
use crate::components::library_removed::LibraryRemoved;
use crate::components::name_editor::NameEditor;
use crate::components::{
    BarHost, Confirm, Dialog, LibraryActivity, RelatedItem, RelatedToolbar, Sort, SortHeader,
    SortLead, track_name, when, when_short,
};
use crate::ctx::link_ctx;
use crate::error::{Error, ErrorSink, Message, import_message};
use crate::l10n::{Phrases, Value, args};
use crate::state::{Change, recording_player_target};
use crate::ui::{
    ContextMenu, Landing, MenuItem, MenuRow, OpenWindows, ProblemMark, RECORDING,
    RecordingProgress, SizeWatch, at_item, carry_recording, focused_item, follow_item, hold_item,
    is_typing, land, press, walk_rows,
};

/// Below this, the entity table's columns cannot hold what they are asked to
/// any more, and read a row down instead of across. A docked library is
/// commonly narrower than this: right-docked windows default to a fifth or so
/// of the workspace.
const NARROW_BELOW: f64 = 30.0 * 16.0;

/// Completed history entries shown per page, newest first -- small enough
/// that a long-lived recording's file log stays a bounded read rather than
/// an unbounded scroll.
const HISTORY_PAGE_SIZE: usize = 10;

/// The kind of drag every recording's name starts, carrying its id, which is
/// what a folder here takes. A lane takes a different kind, which only a
/// recording with audio to place also carries.
const CARRIES: &str = "application/x-livemix-filed-recording";
/// Folders carried by a drag, one to a line.
const CARRIES_FOLDERS: &str = "application/x-livemix-filed-folder";

/// **What an explicit, loss-accepting repair would discard, and the token
/// that binds accepting it to this exact check** -- `Some` only when the
/// last check found a header worth rewriting but blocked on something an
/// ordinary repair cannot carry through. `check.needs_rewrite` and this are
/// never both true at once: whichever the file needs, only one is offered.
/// Whether a recording's file is already kept as FLAC.
fn is_flac(file: &str) -> bool {
    file.rsplit_once('.')
        .is_some_and(|(_, ending)| ending.eq_ignore_ascii_case("flac"))
}

fn loss_preview(check: &api::CheckRecordingResponse) -> Option<(&[api::RepairLossItem], u64, u64)> {
    check.issues.iter().find_map(|issue| match issue {
        api::FileIssue::UnsupportedForRewrite {
            items,
            discarded_bytes,
            token,
        } => Some((items.as_slice(), *discarded_bytes, *token)),
        _ => None,
    })
}

fn history_target_changed(
    previous: Option<(RecordingId, u64)>,
    current: Option<(RecordingId, u64)>,
) -> Option<RecordingId> {
    current.and_then(|(id, revision)| {
        (previous.is_none_or(|(_, old_revision)| old_revision != revision)).then_some(id)
    })
}

pub(crate) enum Msg {
    Changed,
    OperationsChanged,
    /// The desk said a recording changed, on this client or another.
    RecordingsSynced,
    /// A burst of those has passed; take the desk's word once for all of it.
    SyncRecordings,
    /// Draw another pass of the recordings a large folder left out.
    MoreRows,
    /// The desk's Library changed; read it again.
    Reread,
    SetL10n(Phrases),
    Recordings(Option<api::LibraryRecordingsResponse>),
    History(RecordingId, Option<api::RecordingHistoryResponse>),
    ToggleRecording(RecordingId),
    /// Open or close the details dialog.
    Details(bool),
    Sort(Sort),
    AddToPlaylist(RecordingId),
    ShowHistory(RecordingId),
    HistoryPage(RecordingId, usize),
    SetName(RecordingId, String),
    /// A press on a recording, with whether it adds or takes away and
    /// whether it picks the run to it.
    Pick(RecordingId, bool, bool),
    PickAll,
    ClearPicks,
    FileMany(Vec<RecordingId>, String),
    /// Remove everything the warning was asked about.
    RemoveMany,
    /// Rename a recording where its name is shown, or stop renaming.
    BeginRename(Option<RecordingId>),
    SetRenameText(String),
    CommitRename,
    SetFolder(RecordingId, String),
    ToggleFolder(String),
    ChooseSearch(ExplorerSearchChoice),
    SetFolderSearch(String),
    ExplorerChanged(Change<api::ConfigKey>),
    FolderMenu(Option<(String, (f64, f64))>),
    EditFolder(String),
    SetNewFolder(String),
    BeginCreateFolder,
    CancelCreateFolder,
    CreateFolder,
    RenameFolder(String, String),
    RemoveFolder(String, api::FolderContents),
    /// Name a new folder in place, inside the folder given.
    BeginAddFolder(String),
    /// Show the Removed view, or the recordings again.
    ShowRemoved(bool),
    /// Ask before deleting a recording, and what it acts on, from the disk.
    ArmDelete(Option<RecordingId>),
    ArmDeleteSelected,
    /// Pick a folder along with the rest of the selection, or take it away.
    PickFolder(String),
    /// Move folders, with all they hold, into a folder.
    MoveFolders(Vec<String>, String),
    /// Remove or delete the selected folders and recordings together.
    RemoveSelection(api::FolderContents),
    CancelSelection,
    DeleteMany,
    Deleted(RecordingId, api::RetiredTakeResponse),
    /// The desk would not rename a recording to the name it was sent.
    NameRefused(RecordingId, String, api::LibraryRefusal),
    /// The desk would not move a recording into a folder.
    MoveRefused(api::LibraryRefusal),
    /// The desk answered a change to a folder: what the field held and which
    /// folder it was renaming, and why it was refused if it was.
    FolderAnswered(String, Option<String>, Option<api::LibraryRefusal>),
    SetWidth(f64),
    SetOpenWindows(OpenWindows),
    Play(RecordingId),
    Import,
    Imported,
    ImportFiles(Vec<web_sys::File>, String),
    ImportSucceeded(u64, RecordingId),
    ImportFailed(u64, AttrValue),
    RetryImport(u64),
    DismissImport(u64),
    RebuildPeaks(RecordingId),
    PeaksRebuilt(RecordingId, api::RebuildPeaksResponse),
    Check(RecordingId),
    Checked(RecordingId, api::CheckRecordingResponse),
    ArmRepair(Option<RecordingId>),
    Repair(RecordingId),
    ArmRepairLoss(Option<RecordingId>),
    RepairWithLoss(RecordingId),
    Repaired(RecordingId, api::RepairRecordingResponse),
    ArmRemove(Option<RecordingId>),
    ArmRemoveSelected,
    RemoveRecording(RecordingId),
    Convert(RecordingId),
    Converted(RecordingId, api::ConvertRecordingResponse),
    Removed(RecordingId, api::RemoveRecordingResponse),
    BeginRelink(Option<RecordingId>),
    SetRelinkPath(String),
    Relink(RecordingId),
    AcceptRelink(RecordingId),
    Relinked(RecordingId, api::RelinkRecordingResponse),
    Menu(Option<(RecordingId, (f64, f64))>),
    FileMenu(bool),
    /// Show the import-from-project mode, or the recordings again.
    ShowImportFrom(bool),
    /// The project the desk has open, which this Library is of.
    CurrentProject(Option<api::LibraryProject>),
    AskProject,
    Reveal(RecordingId),
    Revealed(RecordingId),
}

/// **A recording being pointed at another file**, typed into its row: the
/// path, the request in flight, and whatever the desk answered last -- a
/// refusal to show beside the field, or a length to warn about before the
/// relink is sent again accepting it.
struct Relink {
    id: RecordingId,
    path: String,
    busy: bool,
    problem: Option<AttrValue>,
    length: Option<api::RelinkLength>,
    focus: bool,
}

#[derive(Clone, PartialEq)]
enum ImportStage {
    Importing,
    Awaiting(RecordingId),
    Failed(AttrValue),
}

struct PendingImport {
    token: u64,
    file: web_sys::File,
    name: String,
    folder: String,
    stage: ImportStage,
}

#[derive(Clone)]
struct HistoryRow {
    key: String,
    at: u64,
    action: api::RecordingHistoryAction,
    outcome: Option<api::RecordingHistoryOutcome>,
    detail: Option<api::RecordingHistoryDetail>,
}

/// How long `recording` plays, in milliseconds.
fn length_ms(recording: &api::LibraryRecording) -> u64 {
    (recording.rate != 0)
        .then(|| recording.frames.saturating_mul(1000) / u64::from(recording.rate))
        .unwrap_or_default()
}

/// **A length as short as a list column can hold it**: minutes and seconds,
/// with the hours before them once there are any. The exact length is in
/// the row's tooltip.
fn short_length(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);

    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

fn history_rows(
    entries: &[api::RecordingHistoryEntry],
    operation: Option<api::RecordingOperation>,
) -> Vec<HistoryRow> {
    let mut rows: Vec<_> = entries
        .iter()
        .map(|entry| HistoryRow {
            key: String::new(),
            at: entry.at,
            action: entry.action.clone(),
            outcome: Some(entry.outcome.clone()),
            detail: entry.detail.clone(),
        })
        .collect();
    if let Some(op) = operation {
        rows.retain(|entry| entry.at != op.started || entry.action != op.action);
        rows.push(HistoryRow {
            key: String::new(),
            at: op.started,
            action: op.action,
            outcome: op.outcome,
            detail: op.detail,
        });
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.at));
    let mut counts = HashMap::<(u64, String), usize>::new();
    for row in &mut rows {
        let action = format!("{:?}", row.action);
        let count = counts.entry((row.at, action.clone())).or_default();
        row.key = format!("{}:{}:{}", row.at, action, count);
        *count += 1;
    }
    rows
}

/// How many pages a completed-history list of `total` entries makes at
/// `page_size` per page -- always at least one, so an empty history still
/// has a page to clamp against instead of dividing by nothing to show.
fn history_page_count(total: usize, page_size: usize) -> usize {
    total.div_ceil(page_size.max(1)).max(1)
}

/// The requested page, bounded to what `page_count` actually holds -- a
/// page past the end (a stale index left over from a shorter list, or one
/// carried over from another recording) reads back as the last real page
/// rather than an empty one.
fn history_clamp_page(page: usize, page_count: usize) -> usize {
    page.min(page_count - 1)
}

struct ImportTransfer {
    request: web_sys::XmlHttpRequest,
    _on_end: Closure<dyn FnMut()>,
}

impl Drop for ImportTransfer {
    fn drop(&mut self) {
        self.request.set_onloadend(None);
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Library {
    _operations: crate::state::Listener<()>,
    _player_loading: crate::state::Listener<()>,
    _folders: crate::state::Listener<()>,
    /// Recordings moved or renamed here that the desk has not answered for
    /// yet, and the folders that changes are still on their way to.
    settling: HashSet<RecordingId>,
    settling_folders: HashSet<String>,
    /// Whether a sync with the desk's recordings is already put off.
    sync_armed: bool,
    /// How many of each folder's recordings are drawn; see [`ROWS_FIRST`].
    row_limit: usize,
    /// Whether the last draw left recordings out, and whether drawing more
    /// is already put off.
    cut_short: Cell<bool>,
    more_armed: bool,
    _recordings: crate::state::Listener<crate::state::Change<api::TrackId>>,
    _recording_problems: crate::state::Listener<()>,
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    errors: ErrorSink,
    _errors_handle: Option<ContextHandle<ErrorSink>>,
    recordings: Rc<Vec<api::LibraryRecording>>,
    loading: bool,
    load_failed: bool,
    history: HashMap<RecordingId, Rc<Vec<api::RecordingHistoryEntry>>>,
    loading_history: HashSet<RecordingId>,
    dirty_history: HashSet<RecordingId>,
    completed_operations: HashMap<RecordingId, u64>,
    /// Whether the details dialog is open.
    details: bool,
    order: Sort,
    /// The details dialog's menu press, which the recording's menu hangs from
    /// while the dialog covers its row.
    details_menu: NodeRef,
    expanded_history: HashSet<RecordingId>,
    selected_history: Option<RecordingId>,
    history_page: HashMap<RecordingId, usize>,
    filter: String,
    folder_search: String,
    _explorer: crate::state::Listener<Change<api::ConfigKey>>,
    folder_menu: Option<(String, (f64, f64))>,
    editing_folder: Option<String>,
    renaming: Option<RecordingId>,
    rename_text: String,
    created_folders: Vec<String>,
    new_folder: String,
    creating_folder: bool,
    root: NodeRef,
    size: SizeWatch,
    narrow: bool,
    import_input: NodeRef,
    next_import: u64,
    pending_imports: Vec<PendingImport>,
    transfers: HashMap<u64, ImportTransfer>,
    import_problem: Option<AttrValue>,
    /// Whether the Removed view stands where the recordings do.
    showing_removed: bool,
    showing_import_from: bool,
    project: Option<api::LibraryProject>,
    _projects: crate::state::Listener<()>,
    /// The recording a delete from the disk is being asked about.
    confirm_delete: Option<RecordingId>,
    /// What that delete reaches: the selection, or that one alone.
    delete_set: Vec<RecordingId>,
    /// The folder a new folder is being named inside, from the +folder on
    /// it; `None` for one named from the File menu, above the list.
    adding_in: Option<String>,
    /// Why the desk would not take the name in the rename field.
    rename_problem: Option<AttrValue>,
    /// Why the desk would not take the name in the folder field.
    folder_problem: Option<AttrValue>,
    /// Why the desk would not move a recording into a folder.
    move_problem: Option<AttrValue>,
    rebuilding_peaks: HashSet<RecordingId>,
    checking: HashSet<RecordingId>,
    checks: HashMap<RecordingId, api::CheckRecordingResponse>,
    repairing: HashSet<RecordingId>,
    confirm_repair: Option<RecordingId>,
    confirm_repair_loss: Option<RecordingId>,
    anchors: HashMap<RecordingId, (NodeRef, NodeRef, NodeRef)>,
    /// Each row's menu button, where a menu or a warning asked for from the
    /// keyboard stands.
    more_anchors: HashMap<RecordingId, NodeRef>,
    removing: HashSet<RecordingId>,
    converting: HashSet<RecordingId>,
    revealing: HashSet<RecordingId>,
    confirm_remove: Option<RecordingId>,
    /// What the remove warning is about: the recording it was asked from, or
    /// every selected one when that recording is among them.
    remove_set: Vec<RecordingId>,
    selection: Selection<RecordingId>,
    /// The folders picked beside the recordings, in the folder being browsed.
    folder_picks: Vec<String>,
    /// The removal of the selection, while it holds a folder and is asked about.
    confirm_selection: Option<api::FolderContents>,
    selection_remove: NodeRef,
    selection_delete: NodeRef,
    confirming_selection: bool,
    /// A recording just filed, whose row the hand follows to its new folder.
    follow: Option<RecordingId>,
    /// Where the hand goes once the folder just opened is drawn.
    land: Option<Landing>,
    relink: Option<Relink>,
    menu: Option<(RecordingId, (f64, f64))>,
    file_menu: bool,
    file_anchor: NodeRef,
}

/// What the desk's answer to moving a recording comes to: the list read again
/// when it moved, and the reason shown when it did not.
/// How many of a folder's recordings are drawn at first, and how many more
/// each pass after: a folder of thousands shows its top at once and fills in
/// the rest a pass at a time, rather than holding the page until it is all
/// drawn.
const ROWS_FIRST: usize = 200;
const ROWS_STEP: usize = 400;

/// How long a burst of recording updates is let run before the rows are
/// brought in line with them, once.
const SYNC_AFTER_MS: i32 = 50;

/// The folders a drag carried, one to a line.
fn unfolders(carried: &str) -> Vec<String> {
    carried
        .lines()
        .filter(|folder| !folder.is_empty())
        .map(str::to_owned)
        .collect()
}

fn moved(refusal: Option<api::LibraryRefusal>) -> Msg {
    match refusal {
        Some(refusal) => Msg::MoveRefused(refusal),
        None => Msg::Reread,
    }
}

impl Library {
    fn explorer_state(&self) -> ExplorerState {
        ExplorerState {
            version: EXPLORER_VERSION,
            folder: self.filter.clone(),
            search: self.folder_search.clone(),
            selected: self
                .selection
                .picked()
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }

    fn publish_explorer(&self) {
        let Some(value) = api::value_of(&self.explorer_state()) else {
            tracing::warn!("could not encode explorer state");
            return;
        };
        self.global.set_config(
            explorer_key(api::ConfigField::Library),
            value,
            api::ConfigScope::Session,
        );
    }

    fn sync_explorer(&mut self) -> bool {
        let Some(state) = self
            .global
            .session_configs()
            .borrow()
            .get(&explorer_key(api::ConfigField::Library))
            .and_then(ExplorerState::decode)
        else {
            let changed = !self.filter.is_empty()
                || !self.folder_search.is_empty()
                || !self.selection.is_empty()
                || !self.folder_picks.is_empty();
            self.filter.clear();
            self.folder_search.clear();
            self.selection.clear();
            self.folder_picks.clear();
            return changed;
        };
        let folders = self.folders();
        let folder = nearest_folder(&state.folder, &folders);
        let selected: Vec<RecordingId> = state
            .selected
            .into_iter()
            .filter_map(|id| id.parse().ok())
            .filter(|id| {
                self.recordings
                    .iter()
                    .any(|recording| recording.recording_id == *id && recording.folder == folder)
            })
            .collect();
        let changed = self.filter != folder
            || self.folder_search != state.search
            || self.selection.picked() != selected.as_slice();
        self.filter = folder;
        self.folder_search = state.search;
        self.selection.replace(selected);
        changed
    }

    fn open_folder(&mut self, folder: String) {
        let folder = nearest_folder(&folder, &self.folders());
        if self.filter != folder {
            self.selection.clear();
            self.folder_picks.clear();
        }
        self.filter = folder;
        self.row_limit = ROWS_FIRST;
        self.publish_explorer();
    }

    /// Open a search result with its row already drawn, including a recording
    /// past the initial deferred page.
    fn choose_search(&mut self, choice: ExplorerSearchChoice) {
        match choice {
            ExplorerSearchChoice::Folder(folder) => self.open_folder(folder),
            ExplorerSearchChoice::Content(id) => {
                let Ok(id) = id.parse::<RecordingId>() else {
                    return;
                };
                let Some(folder) = self
                    .recordings
                    .iter()
                    .find(|recording| recording.recording_id == id)
                    .map(|recording| recording.folder.clone())
                else {
                    return;
                };
                let position = self
                    .recordings
                    .iter()
                    .filter(|recording| recording.folder == folder)
                    .position(|recording| recording.recording_id == id)
                    .unwrap_or_default();
                self.filter = folder;
                self.row_limit = self.row_limit.max(position.saturating_add(1));
                self.selection.only(id);
                self.follow = Some(id);
                self.publish_explorer();
            }
        }
    }
    fn ask(&mut self, ctx: &Context<Self>) {
        self.loading = true;
        self.load_failed = false;
        self.global
            .library_recordings(ctx.link().callback(Msg::Recordings));
    }

    fn ask_history(&mut self, ctx: &Context<Self>, id: RecordingId) {
        if !self.loading_history.insert(id) {
            self.dirty_history.insert(id);
            return;
        }
        let callback = ctx
            .link()
            .callback(move |response| Msg::History(id, response));
        self.global.recording_history(id, callback);
    }

    /// What each recording is called, for the activity area to say which one
    /// work is on.
    fn activity_names(&self) -> Rc<HashMap<RecordingId, AttrValue>> {
        Rc::new(
            self.recordings
                .iter()
                .map(|r| {
                    (
                        r.recording_id,
                        AttrValue::from(recording_name(&self.l10n, r)),
                    )
                })
                .collect(),
        )
    }

    /// The imports this page is sending up, for the activity area.
    fn activity_imports(&self) -> Rc<Vec<ImportActivity>> {
        Rc::new(
            self.pending_imports
                .iter()
                .map(|pending| ImportActivity {
                    key: pending.token,
                    name: pending.name.clone(),
                    failed: match &pending.stage {
                        ImportStage::Failed(reason) => Some(reason.clone()),
                        ImportStage::Importing | ImportStage::Awaiting(_) => None,
                    },
                })
                .collect(),
        )
    }

    fn busy(&self, id: RecordingId) -> bool {
        self.rebuilding(id)
            || self.checking.contains(&id)
            || self.repairing.contains(&id)
            || self.removing.contains(&id)
            || self.converting.contains(&id)
            || self.relink.as_ref().is_some_and(|r| r.id == id && r.busy)
            || self
                .global
                .recording_operation(id)
                .is_some_and(|op| op.outcome.is_none())
    }

    fn rebuilding(&self, id: RecordingId) -> bool {
        self.rebuilding_peaks.contains(&id) || self.global.recording_rebuilding(id)
    }

    fn reveal_recording(&mut self, id: RecordingId) {
        self.details = true;
        self.selection.only(id);
        self.publish_explorer();
        if let Some(folder) = self
            .recordings
            .iter()
            .find(|r| r.recording_id == id)
            .map(|r| r.folder.clone())
        {
            if self.filter != folder {
                self.open_folder(folder);
            }
        }
        self.row_limit = usize::MAX;
    }

    /// Change one field of one recording in the list already on hand, so the
    /// row reflects an edit at once rather than waiting on a fresh fetch.
    fn edit(&mut self, id: RecordingId, apply: impl FnOnce(&mut api::LibraryRecording)) {
        let Some(recordings) = Rc::get_mut(&mut self.recordings) else {
            let mut recordings = (*self.recordings).clone();

            if let Some(recording) = recordings.iter_mut().find(|r| r.recording_id == id) {
                apply(recording);
            }

            self.recordings = Rc::new(recordings);
            return;
        };

        if let Some(recording) = recordings.iter_mut().find(|r| r.recording_id == id) {
            apply(recording);
        }
    }

    /// Where a recording's file is, as a path somebody can paste elsewhere.
    fn path(&self, file: &str) -> String {
        let directory = self.global.transport().borrow().directory.clone();

        if directory.is_empty() {
            return file.to_string();
        }

        format!("{}/{}", directory.trim_end_matches('/'), file)
    }

    /// Every recording, in the order the reader chose.
    fn ordered(&self) -> Vec<&api::LibraryRecording> {
        let mut recordings = self.recordings.iter().collect::<Vec<_>>();
        self.order.sort(
            &mut recordings,
            |recording| recording_name(&self.l10n, recording),
            |recording| recording.modified,
            |recording| length_ms(recording),
        );
        recordings
    }

    fn shown(&self) -> Vec<RecordingId> {
        self.ordered()
            .into_iter()
            .filter(|recording| recording.folder == self.filter)
            .map(|recording| recording.recording_id)
            .collect()
    }

    /// Every folder a recording is filed under, for the filter offered above
    /// the table.
    fn folders(&self) -> Vec<String> {
        folder_names(
            self.recordings
                .iter()
                .map(|r| r.folder.as_str())
                .chain(self.pending_imports.iter().map(|p| p.folder.as_str())),
            &self.created_folders,
        )
    }

    /// The track names using one recording, for the reader who wants to know
    /// where it still plays. A track with no name of its own still counts --
    /// naming it is a separate decision from whether it plays this recording.
    fn uses(&self, uses: &[api::LibraryUse]) -> String {
        let tracks = self.global.tracks().borrow();

        let mut names = uses
            .iter()
            .filter_map(|u| tracks.get(&u.track_id))
            .map(|t| track_name(&self.global, &self.l10n, t))
            .collect::<Vec<_>>();

        names.sort_unstable();
        names.dedup();
        names.join(", ")
    }

    fn history_action(&self, action: &api::RecordingHistoryAction, running: bool) -> AttrValue {
        operation_label(&self.l10n, action, running)
    }

    fn history_outcome(&self, outcome: &api::RecordingHistoryOutcome) -> AttrValue {
        outcome_text(&self.l10n, outcome)
    }

    fn history_status(outcome: &api::RecordingHistoryOutcome) -> &'static str {
        match outcome {
            api::RecordingHistoryOutcome::Succeeded => class::SUCCESS,
            api::RecordingHistoryOutcome::Failed | api::RecordingHistoryOutcome::Refused(_) => {
                class::DANGER
            }
        }
    }

    fn history_file_outcome(&self, outcome: api::FileOutcome) -> AttrValue {
        self.l10n
            .text(match outcome {
                api::FileOutcome::Unchanged => "library-history-file-unchanged",
                api::FileOutcome::Rewritten => "library-history-file-rewritten",
                api::FileOutcome::Refused(_) => "library-history-file-refused",
            })
            .into()
    }

    fn history_waveform_outcome(&self, outcome: api::WaveformOutcome) -> AttrValue {
        self.l10n
            .text(match outcome {
                api::WaveformOutcome::Unchanged => "library-history-waveform-unchanged",
                api::WaveformOutcome::Rebuilt => "library-history-waveform-rebuilt",
                api::WaveformOutcome::Refused(_) => "library-history-waveform-refused",
            })
            .into()
    }

    /// One history row, whether it is a running operation shown ahead of
    /// pagination or a completed entry on the current page -- shared so
    /// paging the completed list never has to duplicate this markup.
    fn history_entry_html(
        &self,
        id: RecordingId,
        recording: &api::LibraryRecording,
        entry: &HistoryRow,
    ) -> Html {
        html! {
            <div key={entry.key.clone()} class={class::LIBRARY_HISTORY_ENTRY} data-test="library-history-entry" data-history-key={entry.key.clone()} aria-busy={entry.outcome.is_none().to_string()}>
                <time class={class::LIBRARY_HISTORY_TIME}>{when(entry.at, self.l10n.text("retired-when-unknown"))}</time>
                <strong class={class::LIBRARY_HISTORY_ACTION} data-test="library-history-action">{self.history_action(&entry.action, entry.outcome.is_none())}</strong>
                if let Some(outcome) = &entry.outcome {
                    <span class={classes!(class::STATUS_LABEL, class::PILL, Self::history_status(outcome))} data-test="library-history-outcome">{self.history_outcome(outcome)}</span>
                } else {
                    <span class={classes!(class::STATUS_LABEL, class::PILL)} data-test="library-history-pending">
                        <icon name="arrow-path" class={classes!(class::INLINE, class::LIBRARY_SPINNER)} aria-hidden="true" />
                        {self.l10n.text("library-history-running")}
                    </span>
                    <div class={class::LIBRARY_HISTORY_DETAIL}><RecordingProgress recording_id={id} compact=true /></div>
                }
                if let Some(detail) = &entry.detail {
                    <span class={class::LIBRARY_HISTORY_DETAIL} data-test="library-history-detail">{match detail {
                        api::RecordingHistoryDetail::Check { issues } if issues.is_empty() => self.l10n.text("library-check-ok").to_string(),
                        api::RecordingHistoryDetail::Check { issues } => issues.iter().map(|issue| self.check_summary(recording, &api::CheckRecordingResponse { operation_id: None, checked: true, refusal: None, repairable: false, needs_rewrite: false, issues: vec![issue.clone()] })).collect::<Vec<_>>().join(" "),
                        api::RecordingHistoryDetail::Repair { file, waveform, accepted_loss_bytes } => {
                            let outcome = format!("{}; {}", self.history_file_outcome(*file), self.history_waveform_outcome(*waveform));
                            match accepted_loss_bytes {
                                Some(bytes) => format!("{outcome} {}", self.l10n.msg("library-history-accepted-loss", &args([("bytes", crate::components::settings::size(*bytes))]))),
                                None => outcome,
                            }
                        }
                        api::RecordingHistoryDetail::TooLoud => self.l10n.text("library-too-loud").to_string(),
                        api::RecordingHistoryDetail::Clipped => self.l10n.text("library-clipped").to_string(),
                    }}</span>
                }
            </div>
        }
    }

    /// **What the recording is**, as one short line: the format widget other
    /// windows use is a row of its own boxes and does not fit a docked
    /// column a fifth that wide, so this reads the same locale keys into a
    /// single string instead.
    fn format_summary(&self, recording: &api::LibraryRecording) -> String {
        let rate = self.l10n.msg(
            "format-rate-value",
            &args([("rate", recording.rate.to_string())]),
        );

        if recording.signal.is_midi() {
            return format!("{rate} · {}", self.l10n.text("format-midi-events"));
        }

        let format = self.l10n.text(match recording.format {
            api::SampleFormat::Float32 => "format-float32",
            api::SampleFormat::Int16 => "format-int16",
            api::SampleFormat::Int24 => "format-int24",
            api::SampleFormat::Int32 => "format-int32",
        });

        let channels = self.l10n.msg(
            "library-channels-value",
            &args([("count", recording.channels.max(1).to_string())]),
        );

        format!("{rate} · {channels} · {format}")
    }

    /// **What the recording is, how long, and when it was made**, as one
    /// short line for the same reason `format_summary` reads as one: a
    /// docked column a fifth of the workspace wide has no room for three of
    /// its own.
    fn detail(&self, recording: &api::LibraryRecording) -> String {
        let length =
            crate::components::timecode(recording.frames as f64 / f64::from(recording.rate.max(1)));
        let format = self.format_summary(recording);
        let when = when(recording.started, self.l10n.text("library-when-unknown"));

        format!("{length} · {format} · {when}")
    }

    /// **What a check found, in one line** -- read from the Check button's
    /// own tooltip, since a docked library has no room to spare for a report
    /// of its own.
    fn check_summary(
        &self,
        recording: &api::LibraryRecording,
        check: &api::CheckRecordingResponse,
    ) -> String {
        if check.issues.is_empty() {
            return self.l10n.text("library-check-ok").to_string();
        }

        let rate = recording.rate.max(1);
        let time = |frames: u64| crate::components::timecode(frames as f64 / f64::from(rate));

        let mut summary = check
            .issues
            .iter()
            .map(|issue| match issue {
                api::FileIssue::HeaderLength {
                    declared_frames,
                    actual_frames,
                } => self.l10n.msg(
                    "library-check-issue-header-length",
                    &args([
                        ("declared", time(*declared_frames)),
                        ("actual", time(*actual_frames)),
                    ]),
                ),
                api::FileIssue::FrameCount {
                    recorded_frames,
                    actual_frames,
                } => self.l10n.msg(
                    "library-check-issue-frame-count",
                    &args([
                        ("recorded", time(*recorded_frames)),
                        ("actual", time(*actual_frames)),
                    ]),
                ),
                api::FileIssue::Peaks => self.l10n.text("library-check-issue-peaks").to_string(),
                api::FileIssue::UnsupportedForRewrite {
                    discarded_bytes, ..
                } => self.l10n.msg(
                    "library-check-issue-unsupported",
                    &args([("bytes", crate::components::settings::size(*discarded_bytes))]),
                ),
            })
            .collect::<Vec<_>>()
            .join(" ");

        if check.repairable {
            summary.push(' ');
            summary.push_str(&self.l10n.text(if check.needs_rewrite {
                "library-check-repairable"
            } else {
                "library-check-fixable"
            }));
        }

        summary
    }

    /// One item an explicit, loss-accepting repair would discard, in plain
    /// language -- the "details on demand" a concise loss summary expands
    /// into.
    fn loss_item_text(&self, item: &api::RepairLossItem) -> String {
        match item {
            api::RepairLossItem::Chunk { id, kind, bytes } => {
                let meaning = self.l10n.text(match kind {
                    api::ChunkKind::Info => "library-repair-loss-kind-info",
                    api::ChunkKind::Broadcast => "library-repair-loss-kind-broadcast",
                    api::ChunkKind::Cue => "library-repair-loss-kind-cue",
                    api::ChunkKind::Sampler => "library-repair-loss-kind-sampler",
                    api::ChunkKind::Fact => "library-repair-loss-kind-fact",
                    api::ChunkKind::Id3 => "library-repair-loss-kind-id3",
                    api::ChunkKind::Other => "library-repair-loss-kind-other",
                });
                self.l10n.msg(
                    "library-repair-loss-item-chunk",
                    &args([
                        ("meaning", meaning.to_string()),
                        ("id", id.clone()),
                        ("bytes", crate::components::settings::size(*bytes)),
                    ]),
                )
            }
            api::RepairLossItem::UnrecognizedTrailingBytes { bytes } => self.l10n.msg(
                "library-repair-loss-item-unrecognized",
                &args([("bytes", crate::components::settings::size(*bytes))]),
            ),
            api::RepairLossItem::ChannelMask { .. } => self
                .l10n
                .text("library-repair-loss-item-channel-mask")
                .to_string(),
        }
    }

    /// Why a rebuild did not run, in plain words -- shown on the row's
    /// problem mark and in the log entry it wrote.
    fn rebuild_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ActionRefusal::Recording) => "library-rebuild-refused-recording",
                Some(api::ActionRefusal::Missing) => "library-rebuild-refused-missing",
                Some(api::ActionRefusal::Removed) => "library-rebuild-refused-removed",
                Some(api::ActionRefusal::Unreadable) => "library-rebuild-refused-unreadable",
                Some(api::ActionRefusal::Busy) => "library-rebuild-refused-busy",
                Some(api::ActionRefusal::Stale) | Some(api::ActionRefusal::Failed) | None => {
                    "library-rebuild-refused-failed"
                }
            })
            .into()
    }

    /// Why a check did not run, in plain words -- same shape as
    /// [`Self::rebuild_refusal_text`].
    fn check_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ActionRefusal::Recording) => "library-check-refused-recording",
                Some(api::ActionRefusal::Missing) => "library-check-refused-missing",
                Some(api::ActionRefusal::Removed) => "library-check-refused-removed",
                Some(api::ActionRefusal::Unreadable) => "library-check-refused-unreadable",
                Some(api::ActionRefusal::Busy) => "library-check-refused-busy",
                Some(api::ActionRefusal::Stale) | Some(api::ActionRefusal::Failed) | None => {
                    "library-check-refused-failed"
                }
            })
            .into()
    }

    /// Why a repair did not do part of its job, in plain words -- read from
    /// the toast a failed repair leaves. [`api::ActionRefusal::Stale`] is the
    /// explicit, loss-accepting path's own refusal: the file changed since it
    /// was last previewed, and a fresh check is needed before trying again.
    fn repair_refusal_text(&self, reason: api::ActionRefusal) -> AttrValue {
        self.l10n
            .text(match reason {
                api::ActionRefusal::Recording => "library-repair-refused-recording",
                api::ActionRefusal::Missing => "library-repair-refused-missing",
                api::ActionRefusal::Removed => "library-repair-refused-removed",
                api::ActionRefusal::Unreadable => "library-repair-refused-unreadable",
                api::ActionRefusal::Busy => "library-repair-refused-busy",
                api::ActionRefusal::Stale => "library-repair-refused-stale",
                api::ActionRefusal::Failed => "library-repair-refused-failed",
            })
            .into()
    }

    /// Why a removal did not run, in plain words -- same shape as
    /// [`Self::rebuild_refusal_text`].
    fn convert_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ActionRefusal::Recording) => "library-convert-refused-recording",
                Some(api::ActionRefusal::Missing) => "library-convert-refused-missing",
                Some(api::ActionRefusal::Removed) => "library-convert-refused-removed",
                Some(api::ActionRefusal::Busy) => "library-convert-refused-busy",
                Some(api::ActionRefusal::Unreadable)
                | Some(api::ActionRefusal::Stale)
                | Some(api::ActionRefusal::Failed)
                | None => "library-convert-refused-failed",
            })
            .into()
    }

    fn remove_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ActionRefusal::Recording) => "library-remove-refused-recording",
                Some(api::ActionRefusal::Missing) => "library-remove-refused-missing",
                Some(api::ActionRefusal::Removed) => "library-remove-refused-removed",
                Some(api::ActionRefusal::Unreadable) => "library-remove-refused-unreadable",
                Some(api::ActionRefusal::Busy) => "library-remove-refused-busy",
                Some(api::ActionRefusal::Stale) | Some(api::ActionRefusal::Failed) | None => {
                    "library-remove-refused-failed"
                }
            })
            .into()
    }

    /// Send the path typed for `id`, accepting the length last warned about
    /// when `accept` is set.
    fn send_relink(&mut self, ctx: &Context<Self>, id: RecordingId, accept: bool) -> bool {
        if self.busy(id) {
            return false;
        }

        let Some(relink) = self.relink.as_mut().filter(|r| r.id == id) else {
            return false;
        };

        let path = relink.path.trim().to_string();

        if path.is_empty() {
            return false;
        }

        let accept_frames = if accept {
            relink.length.map(|length| length.found_frames)
        } else {
            None
        };

        relink.busy = true;
        relink.problem = None;

        self.global.relink_recording(
            id,
            path,
            accept_frames,
            ctx.link()
                .callback(move |response| Msg::Relinked(id, response)),
        );
        true
    }

    /// Why a relink did not run, in plain words, shown beside the path field.
    fn relink_refusal_text(&self, refusal: Option<api::RelinkRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::RelinkRefusal::Recording) => "library-relink-refused-recording",
                Some(api::RelinkRefusal::Missing) => "library-relink-refused-missing",
                Some(api::RelinkRefusal::Removed) => "library-relink-refused-removed",
                Some(api::RelinkRefusal::Present) => "library-relink-refused-present",
                Some(api::RelinkRefusal::NotFound) => "library-relink-refused-not-found",
                Some(api::RelinkRefusal::Unreadable) => "library-relink-refused-unreadable",
                Some(api::RelinkRefusal::Rate) => "library-relink-refused-rate",
                Some(api::RelinkRefusal::Busy) => "library-relink-refused-busy",
                Some(api::RelinkRefusal::Failed) | None => "library-relink-refused-failed",
            })
            .into()
    }

    /// Whether the desk last said this recording's file is gone from the
    /// takes folder, which is when relinking it is offered.
    fn file_missing(&self, id: RecordingId) -> bool {
        self.global
            .recording_problems()
            .borrow()
            .get(&id)
            .is_some_and(|problem| problem.synced == Some(api::ActionRefusal::Missing))
    }

    /// **The path field a missing file is relinked from**, and the warning a
    /// file of another length raises before it is taken. The field is a path
    /// on the desk's own computer, typed rather than browsed: the file is
    /// read there, not uploaded from wherever this page is open.
    fn relink_form(&self, ctx: &Context<Self>, relink: &Relink) -> Html {
        let link = ctx.link();
        let id = relink.id;
        let blank = relink.path.trim().is_empty();

        let warning = relink.length.map(|length| {
            let rate = f64::from(length.rate.max(1));
            let span = |frames: u64| crate::components::timecode(frames as f64 / rate);

            html! {
                <section class={class::LIBRARY_RELINK_WARNING} data-test="library-relink-warning" role="status">
                    <span data-test="library-relink-length">
                        {self.l10n.msg("library-relink-length", &args([
                            ("found", span(length.found_frames)),
                            ("expected", span(length.expected_frames)),
                        ]))}
                    </span>
                    if length.found_frames > length.expected_frames {
                        <span>{self.l10n.text("library-relink-longer")}</span>
                    }
                    if length.shortened > 0 {
                        <span data-test="library-relink-shortened">
                            {self.l10n.msg("library-relink-shortened", &args([("count", Value::from(length.shortened))]))}
                        </span>
                    }
                    if length.stranded > 0 {
                        <span data-test="library-relink-stranded">
                            {self.l10n.msg("library-relink-stranded", &args([("count", Value::from(length.stranded))]))}
                        </span>
                    }
                    <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::DANGER, relink.busy.then_some(class::DISABLED))} disabled={relink.busy} aria-busy={relink.busy.to_string()} data-test="library-relink-accept" onclick={link.callback(move |_: MouseEvent| Msg::AcceptRelink(id))}>
                        {operation_icon("link", relink.busy)}
                        <span>{self.l10n.text("library-relink-accept")}</span>
                    </button>
                </section>
            }
        });

        html! {
            <form class={class::LIBRARY_RELINK} data-test="library-relink" onsubmit={link.callback(move |event: SubmitEvent| { event.prevent_default(); Msg::Relink(id) })}>
                <label class={class::LIBRARY_RELINK_FIELD}>
                    <span class={class::LIBRARY_CARD_META}>{self.l10n.text("library-relink-path")}</span>
                    <input class={class::INPUT_TEXT} type="text" data-test="library-relink-path" placeholder={self.l10n.text("library-relink-placeholder")} value={relink.path.clone()} oninput={link.callback(|event: InputEvent| Msg::SetRelinkPath(event.target_unchecked_into::<HtmlInputElement>().value()))} onkeydown={link.batch_callback(|event: KeyboardEvent| {
                        if event.key() == "Escape" { event.prevent_default(); event.stop_propagation(); Some(Msg::BeginRelink(None)) } else { None }
                    })} />
                </label>
                <div class={sockel::action_row(false, false)}>
                    <button type="submit" class={classes!(sockel::class::BUTTON, sockel::class::PRIMARY, (blank || relink.busy).then_some(class::DISABLED))} disabled={blank || relink.busy} aria-busy={relink.busy.to_string()} data-test="library-relink-save">
                        {operation_icon("link", relink.busy && relink.length.is_none())}
                        <span>{self.l10n.text("library-relink-save")}</span>
                    </button>
                    <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON)} data-test="library-relink-cancel" aria-label={self.l10n.text("cancel")} title={self.l10n.text("cancel")} onclick={link.callback(|_: MouseEvent| Msg::BeginRelink(None))}><icon name="x-mark" /></button>
                </div>
                if let Some(problem) = relink.problem.clone() {
                    <p class={class::LIBRARY_RELINK_PROBLEM} data-test="library-relink-problem" role="alert">{problem}</p>
                }
                {warning}
            </form>
        }
    }

    fn row(&self, ctx: &Context<Self>, recording: &api::LibraryRecording) -> Html {
        let link = ctx.link();
        let id = recording.recording_id;
        let (repair_anchor, remove_anchor, repair_loss_anchor) =
            self.anchors.get(&id).cloned().unwrap_or_default();
        let more_anchor = self.more_anchors.get(&id).cloned().unwrap_or_default();
        let uses = self.uses(&recording.uses);

        let playable =
            !recording.signal.is_midi() && recording_player_target(&self.global, id).is_some();
        let placeable = recording.frames > 0 && !recording.file.is_empty();

        let problem = self
            .global
            .recording_problems()
            .borrow()
            .get(&id)
            .map(|problem| problem.message.clone());

        let armed = self.confirm_repair == Some(id);
        let check = self.checks.get(&id);

        let confirm = armed.then(|| {
            html! {
                <Confirm
                    prompt={self.l10n.msg(
                        "library-repair-prompt",
                        &args([("name", recording_name(&self.l10n, recording))]),
                    )}
                    cost={self.l10n.text("library-repair-cost")}
                    action={self.l10n.text("library-repair")}
                    anchor={repair_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::Repair(id))}
                    oncancel={link.callback(|()| Msg::ArmRepair(None))}
                    test="library-repair-confirm"
                />
            }
        });

        let armed_repair_loss = self.confirm_repair_loss == Some(id);

        let repair_loss_confirm = armed_repair_loss.then(|| {
            let name = recording_name(&self.l10n, recording);

            let cost = check
                .and_then(loss_preview)
                .map(|(_, discarded_bytes, _)| {
                    self.l10n.msg(
                        "library-repair-loss-cost",
                        &args([("bytes", crate::components::settings::size(discarded_bytes))]),
                    )
                })
                .unwrap_or_else(|| self.l10n.text("library-repair-cost").to_string());

            html! {
                <Confirm
                    prompt={self.l10n.msg("library-repair-loss-prompt", &args([("name", name)]))}
                    {cost}
                    action={self.l10n.text("library-repair-loss-action")}
                    anchor={repair_loss_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::RepairWithLoss(id))}
                    oncancel={link.callback(|()| Msg::ArmRepairLoss(None))}
                    test="library-repair-loss-confirm"
                />
            }
        });

        let armed_remove = self.confirm_remove == Some(id);

        let remove_confirm = armed_remove.then(|| {
            let name = recording_name(&self.l10n, recording);

            let many = self.remove_set.len();

            let cost = if many > 1 {
                let used = self.recordings.iter().any(|r| {
                    self.remove_set.contains(&r.recording_id) && !r.uses.is_empty()
                });

                self.l10n.text(if used {
                    "library-remove-many-cost-used"
                } else {
                    "library-remove-many-cost"
                })
                .into()
            } else if recording.uses.is_empty() {
                self.l10n.text("library-remove-cost").into()
            } else {
                AttrValue::from(
                    self.l10n
                        .msg("library-remove-cost-used", &args([("uses", uses.clone())])),
                )
            };

            let prompt = if many > 1 {
                self.l10n
                    .msg("library-remove-many-prompt", &args([("count", many)]))
            } else {
                self.l10n
                    .msg("library-remove-prompt", &args([("name", name)]))
            };

            html! {
                <Confirm
                    {prompt}
                    {cost}
                    action={self.l10n.text("library-remove")}
                    anchor={if self.confirming_selection { self.selection_remove.clone() } else if self.menu.is_some() { remove_anchor.clone() } else { more_anchor.clone() }}
                    onconfirm={link.callback(|()| Msg::RemoveMany)}
                    oncancel={link.callback(|()| Msg::ArmRemove(None))}
                    test="library-remove-confirm"
                    restore_focus=true
                />
            }
        });

        let delete_confirm = (self.confirm_delete == Some(id)).then(|| {
            let many = self.delete_set.len();
            let used = self.recordings.iter().any(|r| {
                self.delete_set.contains(&r.recording_id) && !r.uses.is_empty()
            });

            let prompt = if many > 1 {
                self.l10n
                    .msg("library-delete-many-prompt", &args([("count", many)]))
            } else {
                self.l10n
                    .msg("library-delete-prompt", &args([("name", recording_name(&self.l10n, recording))]))
            };

            html! {
                <Confirm
                    {prompt}
                    cost={self.l10n.text(if used { "library-delete-cost-used" } else { "library-delete-cost" })}
                    action={self.l10n.text("library-delete")}
                    anchor={if self.confirming_selection { self.selection_delete.clone() } else { more_anchor.clone() }}
                    onconfirm={link.callback(|()| Msg::DeleteMany)}
                    oncancel={link.callback(|()| Msg::ArmDelete(None))}
                    test="library-delete-confirm"
                    icon="x-circle"
                    restore_focus=true
                />
            }
        });

        let oncontextmenu = link.batch_callback(move |event: MouseEvent| {
            if event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| {
                    target
                        .closest(".livemix-name-editor")
                        .ok()
                        .flatten()
                        .is_some()
                })
            {
                return None;
            }
            event.prevent_default();
            Some(Msg::Menu(Some((
                id,
                (event.client_x() as f64, event.client_y() as f64),
            ))))
        });
        let key_busy = self.busy(id);
        let up = (!self.filter.is_empty()).then(|| parent_folder(&self.filter).to_owned());
        let onmenukey = link.batch_callback(move |event: KeyboardEvent| {
            let menu_key =
                event.key() == "ContextMenu" || (event.shift_key() && event.key() == "F10");

            if !menu_key && at_item(&event).is_some() {
                let msg = match event.key().as_str() {
                    "F2" => Msg::BeginRename(Some(id)),
                    "Enter" if playable && !key_busy => Msg::Play(id),
                    "Delete" if !key_busy => Msg::ArmRemove(Some(id)),
                    "ArrowLeft" if up.is_some() => Msg::ToggleFolder(up.clone()?),
                    "ArrowUp" | "ArrowDown" => {
                        walk_rows(&event);
                        event.prevent_default();

                        let to = focused_item("data-recording-id")?.parse().ok()?;
                        return Some(Msg::Pick(to, false, event.shift_key()));
                    }
                    _ => {
                        if walk_rows(&event) {
                            event.prevent_default();
                        }

                        return None;
                    }
                };

                event.prevent_default();
                return Some(msg);
            }

            if menu_key {
                if event
                    .target()
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                    .is_some_and(|target| {
                        target
                            .closest(".livemix-name-editor")
                            .ok()
                            .flatten()
                            .is_some()
                    })
                {
                    return None;
                }
                event.prevent_default();
                Some(Msg::Menu(Some((id, (0.0, 0.0)))))
            } else {
                None
            }
        });
        let selected = self.selection.contains(id);
        let onclick = link.batch_callback(move |event: MouseEvent| {
            let on_control = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| {
                    target
                        .closest(".livemix-name-editor, .btn")
                        .ok()
                        .flatten()
                        .is_some()
                });

            if on_control {
                return None;
            }

            let on_mark = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| {
                    target
                        .closest(".livemix-selection-mark")
                        .ok()
                        .flatten()
                        .is_some()
                });

            hold_item(event.target());
            Some(Msg::Pick(
                id,
                on_mark || event.ctrl_key() || event.meta_key(),
                event.shift_key(),
            ))
        });
        let ondblclick = link.batch_callback(move |event: MouseEvent| {
            let on_control = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| {
                    target
                        .closest(".livemix-name-editor, .btn")
                        .ok()
                        .flatten()
                        .is_some()
                });

            (!on_control && playable && !key_busy).then_some(Msg::Play(id))
        });
        let carrying = carried(&self.selection.acting_on(id));
        let carrying_folders =
            (selected && !self.folder_picks.is_empty()).then(|| self.folder_picks.join("\n"));
        let ondragstart = Callback::from(move |event: DragEvent| {
            if let Some(data) = event.data_transfer() {
                _ = data.set_data(CARRIES, &carrying);

                if let Some(folders) = &carrying_folders {
                    _ = data.set_data(CARRIES_FOLDERS, folders);
                }

                if placeable {
                    _ = data.set_data(RECORDING, &id.to_string());
                    carry_recording(Some(id));
                }
            }
        });
        let drag_hint = self
            .l10n
            .text(if selected && self.selection.picked().len() > 1 {
                "library-selection-drag-hint"
            } else if placeable {
                "library-drag-hint"
            } else {
                "library-file-drag-hint"
            });
        let busy = self.busy(id);
        let playing = self.global.player_loading() == Some(id);
        let name = recording_name(&self.l10n, recording);
        let duration =
            crate::components::timecode(recording.frames as f64 / f64::from(recording.rate.max(1)));

        html! {
            <article ref={more_anchor.clone()} class={classes!(class::LIBRARY_CARD, selected.then_some(class::SELECTED))} aria-selected={selected.to_string()} {onclick} data-test="library-row" data-recording-id={id.to_string()} data-file={recording.file.clone()} tabindex="0" data-row="" key={id.to_string()} {oncontextmenu} {ondblclick} onkeydown={onmenukey}>
                <div class={class::BROWSE_HEAD} data-test="library-row-heading">
                    {self.selection.mark_among(id, self.folder_picks.len())}
                    <button type="button" class={classes!(sockel::class::BUTTON, class::LIBRARY_PLAY, (!playable || busy || playing).then_some(class::DISABLED))} disabled={!playable || busy || playing} aria-busy={playing.to_string()} data-test="library-play" title={self.l10n.text("library-play")} aria-label={self.l10n.text("library-play")} onclick={link.callback(move |_: MouseEvent| Msg::Play(id))}>
                        {operation_icon(if recording.signal.is_midi() { "musical-note" } else { "play" }, playing)}
                    </button>
                    if self.renaming == Some(id) && self.details_subject() != Some(id) {
                        {self.rename_editor(ctx, recording)}
                    } else {
                        <div class={class::LIBRARY_RECORDING_PLAYBACK} data-test="library-recording-playback" title={format!("{name}\n{}", self.detail(recording))} aria-description={drag_hint} draggable="true" {ondragstart} ondragend={Callback::from(|_: DragEvent| carry_recording(None))}>
                            <span class={class::LIBRARY_RECORDING_NAME} data-test="library-recording-title">{name}</span>
                            if self.settling.contains(&id) {
                                <icon name="arrow-path" class={class::LIBRARY_SPINNER} data-test="library-settling" title={self.l10n.text("library-settling")} />
                            }
                        </div>
                    }
                    if let Some(problem) = problem.clone() {
                        <ProblemMark class={classes!(class::QUIET, class::ROW_PRESS)} message={AttrValue::from(problem)} test="library-problem" history=true onactivate={Some(link.callback(move |()| Msg::ShowHistory(id)))} />
                    }
                    <span class={classes!(class::SORT_CELL, class::SORT_CELL_MODIFIED)} data-test="library-modified" title={when(recording.modified, self.l10n.text("library-when-unknown"))}>{when_short(recording.modified, &self.l10n)}</span>
                    <span class={classes!(class::SORT_CELL, class::SORT_CELL_SIZE)} data-test="library-length" title={duration}>{short_length(length_ms(recording))}</span>
                </div>
                <RecordingProgress recording_id={id} />
                {confirm}
                {repair_loss_confirm}
                {remove_confirm}
                {delete_confirm}
            </article>
        }
    }

    /// How many items are picked, folders and recordings together.
    fn picked_total(&self) -> usize {
        self.selection.picked().len() + self.folder_picks.len()
    }

    /// What removing the selection reaches: the picked folders that are not
    /// inside another picked one, and the picked recordings they do not hold.
    fn selection_reach(&self) -> (Vec<String>, Vec<RecordingId>) {
        let inside = |folder: &str, of: &str| {
            folder
                .strip_prefix(of)
                .is_some_and(|rest| rest.starts_with('/'))
        };

        let roots = self
            .folder_picks
            .iter()
            .filter(|folder| !self.folder_picks.iter().any(|of| inside(folder, of)))
            .cloned()
            .collect::<Vec<_>>();

        let recordings = self
            .selection
            .picked()
            .iter()
            .copied()
            .filter(|id| {
                !self.recordings.iter().any(|r| {
                    r.recording_id == *id
                        && roots
                            .iter()
                            .any(|root| r.folder == *root || inside(&r.folder, root))
                })
            })
            .collect();

        (roots, recordings)
    }

    /// The warning for removing a selection that holds a folder.
    fn selection_confirm(&self, ctx: &Context<Self>) -> Html {
        let Some(contents) = self.confirm_selection else {
            return html! {};
        };

        let delete = contents == api::FolderContents::Delete;
        let (roots, recordings) = self.selection_reach();
        let picks = roots.iter().map(String::as_str).collect::<Vec<_>>();
        let going = Going::of_folders(
            &self.l10n,
            &picks,
            &recordings,
            &self.folders(),
            &self.recordings,
        );
        let count = self.picked_total();
        let link = ctx.link();

        html! {
            <Confirm
                prompt={self.l10n.msg(if delete { "library-selection-delete-prompt" } else { "library-selection-remove-prompt" }, &args([("count", count)]))}
                cost={AttrValue::from(going.cost(&self.l10n, contents))}
                action={self.l10n.text(if delete { "library-delete" } else { "library-remove" })}
                anchor={if delete { self.selection_delete.clone() } else { self.selection_remove.clone() }}
                onconfirm={link.callback(move |()| Msg::RemoveSelection(contents))}
                oncancel={link.callback(|()| Msg::CancelSelection)}
                test={if delete { "library-delete-confirm" } else { "library-remove-confirm" }}
                icon={if delete { "x-circle" } else { "trash" }}
                restore_focus=true
            />
        }
    }

    /// The one recording picked, when exactly one is.
    fn picked_one(&self) -> Option<RecordingId> {
        match self.selection.picked() {
            [id] => Some(*id),
            _ => None,
        }
    }

    /// The recording the details dialog shows, while it is open.
    fn details_subject(&self) -> Option<RecordingId> {
        if !self.details || self.showing_removed {
            return None;
        }

        self.picked_one()
    }

    /// Load the file history of what the dialog now shows, once.
    fn follow_details(&mut self, ctx: &Context<Self>) {
        let Some(id) = self.details_subject() else {
            return;
        };

        if self.expanded_history.insert(id) {
            self.ask_history(ctx, id);
        }
    }

    /// Where a recording's new name is typed: in its row, or at the top of
    /// the details dialog while that shows it.
    fn rename_editor(&self, ctx: &Context<Self>, recording: &api::LibraryRecording) -> Html {
        let link = ctx.link();

        html! {
            <NameEditor
                test="library-rename-editor"
                field="library-rename-field"
                save="library-rename-save"
                cancel="library-rename-cancel"
                label={self.l10n.text("library-name")}
                save_label={self.l10n.text("library-rename-save")}
                placeholder={AttrValue::from(recording_name(&self.l10n, recording))}
                value={self.rename_text.clone()}
                valid=true
                problem={self.rename_problem.clone()}
                oninput={link.callback(Msg::SetRenameText)}
                onsubmit={link.callback(|()| Msg::CommitRename)}
                oncancel={link.callback(|()| Msg::BeginRename(None))}
            />
        }
    }

    /// **What the selected recording is, and what has been done to it**, in
    /// a dialog over the desk: a docked library is too narrow to read a file
    /// history beside its list. Its actions are the recording's menu, which
    /// the dialog's header opens since the dialog covers the row.
    fn details_dialog(&self, ctx: &Context<Self>) -> Html {
        let Some(recording) = self
            .details_subject()
            .and_then(|id| self.recordings.iter().find(|r| r.recording_id == id))
        else {
            return Html::default();
        };

        let link = ctx.link();
        let id = recording.recording_id;
        let (repair_anchor, _, repair_loss_anchor) =
            self.anchors.get(&id).cloned().unwrap_or_default();
        let uses = self.uses(&recording.uses);
        let check = self.checks.get(&id);
        let busy = self.busy(id);
        let repairing = self.repairing.contains(&id)
            || self
                .global
                .recording_running(id, api::RecordingHistoryAction::Repaired);
        let removing = self.removing.contains(&id)
            || self
                .global
                .recording_running(id, api::RecordingHistoryAction::Retired);
        let history_loading = self.loading_history.contains(&id);
        let (history_pending, history_completed): (Vec<HistoryRow>, Vec<HistoryRow>) =
            history_rows(
                self.history
                    .get(&id)
                    .map_or(&[][..], |entries| entries.as_slice()),
                self.global.recording_operation(id),
            )
            .into_iter()
            .partition(|row| row.outcome.is_none());
        let history_pending = history_pending.into_iter().next();
        let history_pages = history_page_count(history_completed.len(), HISTORY_PAGE_SIZE);
        let history_page = history_clamp_page(
            self.history_page.get(&id).copied().unwrap_or(0),
            history_pages,
        );
        let history_start = history_page * HISTORY_PAGE_SIZE;
        let history_end = (history_start + HISTORY_PAGE_SIZE).min(history_completed.len());
        let history_page_rows = &history_completed[history_start..history_end];
        let menu_open = self.menu.is_some_and(|(menu, _)| menu == id);
        // Escape belongs to a menu or confirmation standing over the dialog
        // first, so one press puts down only that.
        let over = self.menu.is_some()
            || self.confirm_repair.is_some()
            || self.confirm_repair_loss.is_some()
            || self.confirm_remove.is_some()
            || self.confirm_delete.is_some();
        let onkeydown = link.batch_callback(move |event: KeyboardEvent| {
            if event.key() != "Escape" || over {
                return None;
            }

            event.prevent_default();
            event.stop_propagation();
            Some(Msg::Details(false))
        });

        html! {
            <Dialog
                test="library-recording-details"
                icon="information-circle"
                title={recording_name(&self.l10n, recording)}
                {onkeydown}
                actions={html! {
                    <button ref={self.details_menu.clone()} type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON)} data-test="library-details-menu" title={self.l10n.text("library-menu")} aria-label={self.l10n.text("library-menu")} aria-haspopup="menu" aria-expanded={menu_open.to_string()} onclick={link.callback(move |_: MouseEvent| Msg::Menu(Some((id, (0.0, 0.0)))))}>
                        <icon name="ellipsis-horizontal" />
                    </button>
                }}
                on_close={link.callback(|()| Msg::Details(false))}
            >
                <div class={classes!(stack(Gap::Tight), class::LIBRARY_DETAILS)} data-recording-id={id.to_string()}>
                    if self.renaming == Some(id) {
                        {self.rename_editor(ctx, recording)}
                    }
                    <span class={class::LIBRARY_CARD_META} data-test="library-detail">{self.detail(recording)}</span>
                    <span class={class::LIBRARY_CARD_USAGE} data-test="library-uses">
                        {if recording.uses.is_empty() { self.l10n.text("library-unused").to_string() } else { self.l10n.msg("library-used-on", &args([("tracks", uses.clone())])) }}
                    </span>
                    if let Some(relink) = self.relink.as_ref().filter(|r| r.id == id) {
                        {self.relink_form(ctx, relink)}
                    }
                    if recording.too_loud {
                        <div class={cluster(Gap::Medium, Justify::Start, Align::Center, true, false)} data-test="library-too-loud" role="status">
                            <span class={classes!(class::STATUS_LABEL, class::WARNING)}>{self.l10n.text("library-too-loud-label")}</span>
                            <span class={class::LIBRARY_CHECK_SUMMARY}>{self.l10n.text("library-too-loud")}</span>
                        </div>
                    }
                    if recording.clipped {
                        <div class={cluster(Gap::Medium, Justify::Start, Align::Center, true, false)} data-test="library-clipped" role="status">
                            <span class={classes!(class::STATUS_LABEL, class::WARNING)}>{self.l10n.text("library-clipped-label")}</span>
                            <span class={class::LIBRARY_CHECK_SUMMARY}>{self.l10n.text("library-clipped")}</span>
                        </div>
                    }
                    if let Some(check) = check {
                        <div class={cluster(Gap::Medium, Justify::Start, Align::Center, true, false)} data-test="library-check-result" role="status">
                            <span class={classes!(class::STATUS_LABEL, if check.issues.is_empty() { class::SUCCESS } else { class::WARNING })}>
                                {self.l10n.text(if check.issues.is_empty() { "library-check-clear" } else { "library-check-found" })}
                            </span>
                            if !check.issues.is_empty() {
                                <span class={class::LIBRARY_CHECK_SUMMARY}>{self.check_summary(recording, check)}</span>
                            }
                            if check.needs_rewrite {
                                <button ref={repair_anchor.clone()} type="button" class={classes!(sockel::class::BUTTON, sockel::class::DANGER, busy.then_some(class::DISABLED))} data-test="library-repair" title={self.l10n.text("library-repair-hint")} aria-label={self.l10n.text("library-repair")} disabled={busy} aria-busy={repairing.to_string()} onclick={link.callback(move |_: MouseEvent| Msg::ArmRepair(Some(id)))}>
                                    {operation_icon("exclamation-triangle", repairing)}
                                </button>
                            } else if check.repairable {
                                <button type="button" class={classes!(sockel::class::BUTTON, busy.then_some(class::DISABLED))} data-test="library-fix" title={self.l10n.text("library-fix-hint")} aria-label={self.l10n.text("library-fix-action")} disabled={busy} aria-busy={repairing.to_string()} onclick={link.callback(move |_: MouseEvent| Msg::Repair(id))}>
                                    {operation_icon("wrench", repairing)}
                                </button>
                            }
                            if let Some((items, discarded_bytes, _)) = loss_preview(check) {
                                <div class={class::LIBRARY_REPAIR_LOSS} data-test="library-repair-loss-preview">
                                    <span class={class::LIBRARY_REPAIR_LOSS_SUMMARY} data-test="library-repair-loss-summary">
                                        {self.l10n.msg("library-repair-loss-summary", &args([("bytes", crate::components::settings::size(discarded_bytes))]))}
                                    </span>
                                    <details class={class::LIBRARY_REPAIR_LOSS_DETAILS} data-test="library-repair-loss-details">
                                        <summary tabindex="0" onkeydown={press()}>{self.l10n.text("library-repair-loss-details-toggle")}</summary>
                                        <ul>
                                            {for items.iter().map(|item| html! {
                                                <li>{self.loss_item_text(item)}</li>
                                            })}
                                        </ul>
                                    </details>
                                    <button ref={repair_loss_anchor.clone()} type="button" class={classes!(sockel::class::BUTTON, sockel::class::DANGER, busy.then_some(class::DISABLED))} data-test="library-repair-loss" title={self.l10n.text("library-repair-loss-hint")} aria-label={self.l10n.text("library-repair-loss-action")} disabled={busy} aria-busy={repairing.to_string()} onkeydown={press()} onclick={link.callback(move |_: MouseEvent| Msg::ArmRepairLoss(Some(id)))}>
                                        {operation_icon("scissors", repairing)}
                                    </button>
                                </div>
                            }
                        </div>
                    }
                    <section class={class::LIBRARY_HISTORY} data-test="library-history">
                        <strong class={class::SECTION_LABEL}>{self.l10n.text("library-history")}</strong>
                            if self.history.contains_key(&id) || history_pending.is_some() || !history_completed.is_empty() {
                                if history_pending.is_none() && history_completed.is_empty() {
                                    <p class={class::LIBRARY_EMPTY} data-test="library-history-empty">{self.l10n.text("library-history-empty")}</p>
                                }
                                if let Some(entry) = &history_pending {
                                    {self.history_entry_html(id, recording, entry)}
                                }
                                {for history_page_rows.iter().map(|entry| self.history_entry_html(id, recording, entry))}
                                if history_pages > 1 {
                                    <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::LIBRARY_HISTORY_PAGINATION)} data-test="library-history-pagination">
                                        <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::LIBRARY_HISTORY_PREV)} data-test="library-history-prev" disabled={history_page == 0} title={self.l10n.text("library-history-prev")} aria-label={self.l10n.text("library-history-prev")} onclick={link.callback(move |_: MouseEvent| Msg::HistoryPage(id, history_page.saturating_sub(1)))}>
                                            <icon name="chevron-left" aria-hidden="true" />
                                        </button>
                                        <span class={class::LIBRARY_HISTORY_RANGE} data-test="library-history-range">{self.l10n.msg("library-history-range", &args([("start", (history_start + 1).to_string()), ("end", history_end.to_string()), ("total", history_completed.len().to_string())]))}</span>
                                        <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::LIBRARY_HISTORY_NEXT)} data-test="library-history-next" disabled={history_page + 1 >= history_pages} title={self.l10n.text("library-history-next")} aria-label={self.l10n.text("library-history-next")} onclick={link.callback(move |_: MouseEvent| Msg::HistoryPage(id, history_page + 1))}>
                                            <icon name="chevron-right" aria-hidden="true" />
                                        </button>
                                    </div>
                                }
                            } else if !history_loading {
                                <p class={class::LIBRARY_EMPTY}>{self.l10n.text("library-history-load-failed")}</p>
                            }
                    </section>
                    if removing {
                        <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::DANGER, class::DISABLED)} disabled=true aria-busy="true" data-test="library-removing" title={self.l10n.text("library-remove-running")} aria-label={self.l10n.text("library-remove-running")}>
                            {operation_icon("trash", true)}
                        </button>
                    }
                </div>
            </Dialog>
        }
    }

    /// Where an import lands: the folder being browsed, or the unfiled heap
    /// when nothing narrows the list.
    fn import_destination(&self) -> String {
        if self.filter.is_empty() {
            self.l10n.text("library-unfiled").to_string()
        } else {
            self.filter.clone()
        }
    }

    /// Whether a file is on its way to becoming a recording. A failed one is
    /// not: it is sitting in the list waiting to be retried or dismissed, and
    /// it must not hold the next import back.
    fn importing(&self) -> bool {
        self.pending_imports
            .iter()
            .any(|pending| !matches!(pending.stage, ImportStage::Failed(_)))
    }

    /// **The window's one menu**, standing in the band its chrome leaves
    /// above the page rather than in a band of the page's own.
    ///
    /// This window used to carry two rows of buttons, one over each list, and
    /// not one press on either acted on the row it stood over: importing,
    /// making a folder and rereading a list are all things the window does.
    /// They read as list controls only because of where they sat.
    ///
    /// Projects are deliberately not here. The tracks editor owns them: it
    /// shows the timeline a save writes and an open replaces, and this window
    /// can do neither.
    fn command_bar(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let can_detail =
            !self.showing_removed && !self.showing_import_from && self.picked_one().is_some();

        let items = vec![
            RelatedItem {
                test: "library-file",
                icon: "document",
                tooltip: self.l10n.text("library-file-hint").into(),
                label: Some(self.l10n.text("library-file").into()),
                opens: true,
                node_ref: self.file_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::FileMenu(true)),
                ..Default::default()
            },
            RelatedItem {
                test: "library-details",
                icon: "information-circle",
                tooltip: self
                    .l10n
                    .text(if can_detail {
                        "library-details-hint"
                    } else {
                        "library-details-pick"
                    })
                    .into(),
                label: Some(self.l10n.text("library-recording-details").into()),
                disabled: !can_detail,
                onpress: link.callback(|_: MouseEvent| Msg::Details(true)),
                ..Default::default()
            },
        ];

        html! {
            <>
                <RelatedToolbar
                    label={self.l10n.text("library-menus-label")}
                    host={ctx.props().menus.clone()}
                    {items}
                />
                <LibraryActivity host={ctx.props().menus.clone()} names={self.activity_names()} imports={self.activity_imports()} />
                {self.file_menu(ctx)}
            </>
        }
    }

    /// **What the window can do, under one word.**
    ///
    /// Import wears where it will land. The destination follows whichever
    /// folder is being browsed, so it is a different answer from one press to
    /// the next, and a take filed somewhere unexpected is tedious to find
    /// again. It is read here rather than from a band because the answer is
    /// only wanted at the moment of pressing, and because a folder somebody
    /// named is as long as they made it -- which a band a docked window is
    /// only a fifth of a workspace wide has no room for.
    ///
    /// The rule splits acting on the library from rereading it, which is the
    /// difference between a press that changes something and one that does not.
    fn file_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.file_menu {
            return Html::default();
        }

        let link = ctx.link();
        let importing = self.importing();

        html! {
            <ContextMenu
                icon="document"
                prompt={self.l10n.text("library-file")}
                anchor={self.file_anchor.clone()}
                on_close={link.callback(|()| Msg::FileMenu(false))}
            >
                <menu-group>
                    <MenuItem
                        test="library-import"
                        busy={importing}
                        disabled={importing}
                        title={self.l10n.msg("library-import", &args([("folder", self.import_destination())]))}
                        onclick={link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::Import]
                        })}
                    >
                        <icon
                            name={if importing { "arrow-path" } else { "arrow-up-tray" }}
                            class={classes!(class::MENU_GLYPH, importing.then_some(class::LIBRARY_SPINNER))}
                            aria-hidden="true"
                        />
                        <span>{self.l10n.text("library-import-label")}</span>
                        <span class={class::LIBRARY_IMPORT_TARGET} data-test="library-import-target">
                            {self.import_destination()}
                        </span>
                    </MenuItem>
                    {MenuRow::new(
                        "library-import-from",
                        "arrow-down-on-square",
                        self.l10n.text(if self.project.is_some() { "library-import-from-menu-hint" } else { "library-import-from-no-project" }),
                        self.l10n.text("library-import-from"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::ShowImportFrom(true)]
                        }),
                    ).disabled(self.project.is_none()).opens().render()}
                    {MenuRow::new(
                        "library-new-folder-action",
                        "folder-plus",
                        self.l10n.text("library-new-folder-hint"),
                        self.l10n.text("library-new-folder"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::BeginCreateFolder]
                        }),
                    ).opens().render()}
                </menu-group>

                <separator />

                <menu-group>
                    {MenuRow::new(
                        "library-removed-open",
                        "trash",
                        self.l10n.text("library-removed-hint"),
                        self.l10n.text("library-removed"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::ShowRemoved(true)]
                        }),
                    ).opens().render()}
                </menu-group>
            </ContextMenu>
        }
    }

    /// Whose recordings the list is: the open project's, or the ones that
    /// belong to none.
    fn scope_head(&self) -> Html {
        let (text, hint) = match &self.project {
            Some(project) => (
                self.l10n.msg(
                    "library-scope-project",
                    &args([("name", project.name.clone())]),
                ),
                self.l10n.text("library-scope-project-hint"),
            ),
            None => (
                self.l10n.text("library-scope-none").to_string(),
                self.l10n.text("library-scope-none-hint"),
            ),
        };

        html! {
            <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::INSET)} data-test="library-scope" data-project={self.project.as_ref().map(|project| project.name.clone())} title={hint}>
                <icon name={if self.project.is_some() { "folder-open" } else { "archive-box" }} aria-hidden="true" />
                <strong class={class::FILL} data-test="library-scope-title">{text}</strong>
            </div>
        }
    }

    /// **What one recording offers.** The rule fences the rows that only look
    /// at the file off from the ones that rewrite or retire it, so a press
    /// that cannot be taken back is never the neighbour of one that can.
    fn card_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((id, at)) = self.menu else {
            return html! {};
        };
        let Some(recording) = self.recordings.iter().find(|r| r.recording_id == id) else {
            return html! {};
        };
        let (repair_anchor, remove_anchor, repair_loss_anchor) =
            self.anchors.get(&id).cloned().unwrap_or_default();
        let link = ctx.link();
        let busy = self.busy(id);
        let rebuilding = self.rebuilding(id);
        let checking = self.checking.contains(&id)
            || self
                .global
                .recording_running(id, api::RecordingHistoryAction::Checked);
        let repairing = self.repairing.contains(&id)
            || self
                .global
                .recording_running(id, api::RecordingHistoryAction::Repaired);
        let removing = self.removing.contains(&id)
            || self
                .global
                .recording_running(id, api::RecordingHistoryAction::Retired);
        let converting = self.converting.contains(&id)
            || self
                .global
                .recording_running(id, api::RecordingHistoryAction::Converted);
        let convertible =
            !recording.signal.is_midi() && !is_flac(&recording.file) && !self.file_missing(id);
        let revealing = self.revealing.contains(&id);
        let acting = self.selection.acting_on(id);
        let anchor = if self.details_subject() == Some(id) {
            self.details_menu.clone()
        } else {
            self.more_anchors.get(&id).cloned().unwrap_or_default()
        };
        let prompt = if acting.len() > 1 {
            AttrValue::from(
                self.l10n
                    .msg("selection-count", &args([("count", acting.len())])),
            )
        } else {
            self.l10n.text("library-menu").into()
        };
        html! {
            <ContextMenu icon="musical-note" restore_focus=true at={(at != (0.0, 0.0)).then_some(at)} {anchor} on_close={link.callback(|()| Msg::Menu(None))} {prompt}>
                <RecordingProgress recording_id={id} />
                <menu-group>
                    if self.details_subject() != Some(id) {
                        <MenuItem test="library-menu-details" onclick={link.callback(move |_| Msg::ToggleRecording(id))}>{menu_icon("adjustments-horizontal", false, false)}{self.l10n.text("library-recording-details")}</MenuItem>
                    }
                    if !recording.signal.is_midi() {
                        <MenuItem test="library-add-to-playlist" onclick={link.callback(move |_| Msg::AddToPlaylist(id))}>{menu_icon("queue-list", false, false)}{self.l10n.text("library-add-to-playlist")}</MenuItem>
                    }
                    <MenuItem test="library-menu-rename" onclick={link.batch_callback(move |_| vec![Msg::Menu(None), Msg::BeginRename(Some(id))])}>{menu_icon("pencil-square", false, false)}{self.l10n.text("library-rename")}</MenuItem>
                    if !recording.signal.is_midi() {
                        <MenuItem test="library-menu-rebuild" disabled={busy} busy={rebuilding} title={self.l10n.text("library-rebuild")} onclick={link.callback(move |_| Msg::RebuildPeaks(id))}>{menu_icon("arrow-path", rebuilding, false)}{self.l10n.text("library-rebuild-action")}</MenuItem>
                        <MenuItem test="library-menu-check" disabled={busy} busy={checking} title={self.l10n.text("library-check")} onclick={link.callback(move |_| Msg::Check(id))}>{menu_icon("check", checking, false)}{self.l10n.text("library-check-action")}</MenuItem>
                    }
                    if convertible {
                        <MenuItem test="library-menu-convert" disabled={busy} busy={converting} title={self.l10n.text("library-convert-hint")} onclick={link.callback(move |_| Msg::Convert(id))}>{menu_icon("archive-box", converting, false)}{self.l10n.text("library-convert-action")}</MenuItem>
                    }
                    if self.file_missing(id) {
                        <MenuItem test="library-menu-relink" disabled={busy} title={self.l10n.text("library-relink-hint")} onclick={link.callback(move |_| Msg::BeginRelink(Some(id)))}>{menu_icon("link", false, false)}{self.l10n.text("library-relink-action")}</MenuItem>
                    }
                    <MenuItem test="library-copy-path" label={self.l10n.text("tracks-take-copy-path")} title={self.l10n.text("tracks-take-copy-path")} onclick={link.callback({ let path = self.path(&recording.file); move |_| { crate::ui::copy(&path); Msg::Menu(None) } })}>{menu_icon("clipboard-document", false, false)}{self.l10n.text("library-copy-path-action")}</MenuItem>
                    <MenuItem test="library-reveal" disabled={revealing} busy={revealing} title={self.l10n.text("tracks-take-reveal")} onclick={link.callback(move |_| Msg::Reveal(id))}>{menu_icon("folder-open", revealing, false)}{self.l10n.text("library-reveal-action")}</MenuItem>
                </menu-group>

                <separator />

                <menu-group>
                    if let Some(check) = self.checks.get(&id) {
                        if check.needs_rewrite {
                            <MenuItem node_ref={repair_anchor.clone()} danger=true test="library-menu-repair" disabled={busy} busy={repairing} onclick={link.callback(move |_| Msg::ArmRepair(Some(id)))}>{menu_icon("exclamation-triangle", repairing, true)}{self.l10n.text("library-repair")}</MenuItem>
                        } else if check.repairable {
                            <MenuItem test="library-menu-fix" disabled={busy} busy={repairing} onclick={link.callback(move |_| Msg::Repair(id))}>{menu_icon("wrench", repairing, false)}{self.l10n.text("library-fix-action")}</MenuItem>
                        }
                        if loss_preview(check).is_some() {
                            <MenuItem node_ref={repair_loss_anchor.clone()} danger=true test="library-menu-repair-loss" disabled={busy} busy={repairing} title={self.l10n.text("library-repair-loss-hint")} onclick={link.callback(move |_| Msg::ArmRepairLoss(Some(id)))}>{menu_icon("scissors", repairing, true)}{self.l10n.text("library-repair-loss-action")}</MenuItem>
                        }
                    }
                    <MenuItem node_ref={remove_anchor.clone()} danger=true test="library-remove" disabled={busy} busy={removing} title={self.l10n.text("library-remove-hint")} onclick={link.callback(move |_| Msg::ArmRemove(Some(id)))}>{menu_icon("trash", removing, true)}{self.l10n.text("library-remove")}</MenuItem>
                    <MenuItem danger=true test="library-delete" disabled={busy} title={self.l10n.text("library-delete-hint")} onclick={link.callback(move |_| Msg::ArmDelete(Some(id)))}>{menu_icon("x-circle", false, true)}{self.l10n.text("library-delete")}</MenuItem>
                </menu-group>
            </ContextMenu>
        }
    }

    fn browser_folders(
        &self,
        ctx: &Context<Self>,
        shown: &[&api::LibraryRecording],
        shown_pending: &[&PendingImport],
    ) -> Vec<Html> {
        vec![self.folder_html(ctx, &self.filter, &self.folders(), shown, shown_pending)]
    }

    /// **One folder, and the folders inside it**, each nested in the one it
    /// is in. The top folder, /, stands beside the others rather than around
    /// them.
    fn folder_html(
        &self,
        ctx: &Context<Self>,
        folder: &str,
        all: &[String],
        shown: &[&api::LibraryRecording],
        shown_pending: &[&PendingImport],
    ) -> Html {
        let link = ctx.link();
        let folder = folder.to_owned();
        let recordings = shown
            .iter()
            .copied()
            .filter(|recording| recording.folder == folder)
            .collect::<Vec<_>>();
        let pending = shown_pending
            .iter()
            .copied()
            .filter(|pending| pending.folder == folder)
            .collect::<Vec<_>>();
        let inside = explorer_children(&folder, all)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let count = recordings.len() + pending.len();
        let label = if folder.is_empty() {
            self.l10n.text("library-unfiled").into()
        } else {
            AttrValue::from(
                folder
                    .rsplit_once('/')
                    .map_or(folder.as_str(), |(_, name)| name)
                    .to_owned(),
            )
        };
        let expanded = true;
        if expanded && recordings.len() > self.row_limit {
            self.cut_short.set(true);
        }
        let choose = folder.clone();
        let menu = folder.clone();
        let file = folder.clone();
        let add = folder.clone();
        let adding = (self.creating_folder
            && self.editing_folder.is_none()
            && self.adding_in.as_deref() == Some(folder.as_str()))
        .then(|| self.folder_editor(ctx));
        html! {
            <Folder
                key={folder.clone()}
                bare=true
                test="library"
                folder={folder.clone()}
                {label}
                {count}
                {expanded}
                selected={self.filter == folder}
                busy={self.settling_folders.contains(&folder)}
                ontoggle={link.callback(move |()| Msg::ToggleFolder(choose.clone()))}
                onparent={link.callback({ let parent = parent_folder(&folder).to_owned(); move |()| Msg::ToggleFolder(parent.clone()) })}
                onmenu={link.callback(move |at| Msg::FolderMenu(Some((menu.clone(), at))))}
                onadd={Some(link.callback(move |()| Msg::BeginAddFolder(add.clone())))}
                renaming={(self.editing_folder.as_deref() == Some(folder.as_str())).then(|| self.folder_editor(ctx))}
                carries={CARRIES}
                onfile={link.callback(move |carried: String| {
                    Msg::FileMany(uncarried(&carried), file.clone())
                })}
                moves={CARRIES_FOLDERS}
                onmove={link.callback({ let into = folder.clone(); move |carried: String| Msg::MoveFolders(unfolders(&carried), into.clone()) })}
            >
                {for adding}
                {for inside.into_iter().map(|child| {
                    let label = explorer_child_label(&folder, &child).to_owned();
                    let open = child.clone();
                    let menu = child.clone();
                    let add = child.clone();
                    let file = child.clone();
                    let adding = self.creating_folder
                        && self.editing_folder.is_none()
                        && self.adding_in.as_deref() == Some(child.as_str());
                    html! {
                        <Folder
                            key={child.clone()}
                            test="library"
                            folder={child.clone()}
                            {label}
                            count={self.recordings.iter().filter(|item| item.folder == child).count() + self.pending_imports.iter().filter(|item| item.folder == child).count()}
                            expanded={adding}
                            selected={false}
                            picked={self.folder_picks.contains(&child)}
                            marked={self.picked_total() > 1}
                            onpick={Some(link.callback({ let pick = child.clone(); move |()| Msg::PickFolder(pick.clone()) }))}
                            busy={false}
                            ontoggle={link.callback(move |()| Msg::ToggleFolder(open.clone()))}
                            onparent={link.callback({ let parent = parent_folder(&folder).to_owned(); move |()| Msg::ToggleFolder(parent.clone()) })}
                            onmenu={link.callback(move |at| Msg::FolderMenu(Some((menu.clone(), at))))}
                            onadd={Some(link.callback(move |()| Msg::BeginAddFolder(add.clone())))}
                            renaming={(self.editing_folder.as_deref() == Some(child.as_str())).then(|| self.folder_editor(ctx))}
                            carries={CARRIES}
                            onfile={link.callback(move |carried: String| Msg::FileMany(uncarried(&carried), file.clone()))}
                            moves={CARRIES_FOLDERS}
                            onmove={link.callback({ let into = child.clone(); move |carried: String| Msg::MoveFolders(unfolders(&carried), into.clone()) })}
                            ondrag={Some(self.folder_drag(&child))}
                        >{for adding.then(|| self.folder_editor(ctx))}</Folder>
                    }
                })}
                {for pending.into_iter().map(|pending| self.pending_row(ctx, pending))}
                {for recordings.into_iter().take(self.row_limit).map(|recording| self.row(ctx, recording))}
            </Folder>
        }
    }

    /// What a drag started on the folder `child` carries: the picked folders
    /// when it is one of them, and the picked recordings with them.
    fn folder_drag(&self, child: &str) -> Callback<DragEvent> {
        let folders = if self.folder_picks.iter().any(|p| p == child) {
            self.folder_picks.join("\n")
        } else {
            child.to_owned()
        };
        let recordings = (self.folder_picks.iter().any(|p| p == child)
            && !self.selection.is_empty())
        .then(|| carried(self.selection.picked()));

        Callback::from(move |event: DragEvent| {
            if let Some(data) = event.data_transfer() {
                _ = data.set_data(CARRIES_FOLDERS, &folders);

                if let Some(recordings) = &recordings {
                    _ = data.set_data(CARRIES, recordings);
                }
            }
        })
    }

    fn folder_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((folder, at)) = &self.folder_menu else {
            return html! {};
        };
        let rename = folder.clone();
        let remove = folder.clone();
        let delete = folder.clone();
        let going = Going::of_folders(
            &self.l10n,
            &[folder.as_str()],
            &[],
            &self.folders(),
            &self.recordings,
        );
        let ondelete = ctx
            .link()
            .callback(move |()| Msg::RemoveFolder(delete.clone(), api::FolderContents::Delete));
        html! {
            <FolderMenu
                test="library"
                folder={folder.clone()}
                at={*at}
                empty={self.folder_is_empty(folder)}
                remove_cost={Some(AttrValue::from(going.cost(&self.l10n, api::FolderContents::Trash)))}
                delete={going.has_recordings().then(|| (AttrValue::from(going.cost(&self.l10n, api::FolderContents::Delete)), ondelete))}
                onrename={ctx.link().callback(move |()| Msg::EditFolder(rename.clone()))}
                onremove={ctx.link().callback(move |()| Msg::RemoveFolder(remove.clone(), api::FolderContents::Trash))}
                onclose={ctx.link().callback(|()| Msg::FolderMenu(None))}
            />
        }
    }

    /// **Take the desk's word on where each shown recording is filed and
    /// what it is called**, so a move or rename made on another client shows
    /// here too. When the recordings the desk would list -- those with a file
    /// and not in Trash -- are not the ones shown, something was removed,
    /// restored or added elsewhere, and the list is read again; not while an
    /// import of this client's own is on its way, nor while the look through
    /// the takes folder runs, each of which reads it again once it lands.
    fn sync_recordings(&mut self, ctx: &Context<Self>) -> bool {
        let global = self.global.recordings().borrow();

        if global.is_empty() {
            return false;
        }

        let listed = global
            .values()
            .filter(|r| !r.file.is_empty() && !r.removed)
            .count();

        let mut rows = None;
        let mut stale = listed != self.recordings.len() && self.pending_imports.is_empty();

        for (at, row) in self.recordings.iter().enumerate() {
            let Some(known) = global.get(&row.recording_id).filter(|known| !known.removed) else {
                stale = true;
                continue;
            };

            if row.folder == known.folder && row.name == known.name && row.file == known.file {
                continue;
            }

            let rows = rows.get_or_insert_with(|| (*self.recordings).clone());
            rows[at].folder = known.folder.clone();
            rows[at].name = known.name.clone();
            rows[at].file = known.file.clone();
        }

        drop(global);

        if stale && !self.loading {
            self.ask(ctx);
        }

        match rows {
            Some(rows) => {
                self.recordings = Rc::new(rows);
                true
            }
            None => false,
        }
    }

    /// Whether nothing is filed in `folder`: no recording, no import on its
    /// way there, and no folder inside it.
    fn folder_is_empty(&self, folder: &str) -> bool {
        let inside = format!("{folder}/");
        let holds = |filed: &str| filed == folder || filed.starts_with(&inside);

        !self.recordings.iter().any(|r| holds(&r.folder))
            && !self.pending_imports.iter().any(|p| holds(&p.folder))
            && !self.folders().iter().any(|f| f.starts_with(&inside))
    }

    /// Where the folder named `text` in the folder field would be: beside
    /// the one being renamed, inside the one it is being made in, or at the
    /// top.
    fn new_folder_path(&self, text: &str) -> String {
        match (self.editing_folder.as_deref(), self.adding_in.as_deref()) {
            (Some(old), _) => sibling_folder(old, text),
            (None, Some(parent)) if !parent.is_empty() => format!("{parent}/{text}"),
            _ => text.to_owned(),
        }
    }

    fn folder_editor(&self, ctx: &Context<Self>) -> Html {
        let folder = self.new_folder_path(self.new_folder.trim());
        let valid = valid_folder_name(&folder, self.editing_folder.as_deref(), &self.folders());
        html! {
            <FolderEditor
                test="library"
                renaming={self.editing_folder.is_some()}
                value={self.new_folder.clone()}
                {valid}
                problem={self.folder_problem.clone()}
                oninput={ctx.link().callback(Msg::SetNewFolder)}
                onsubmit={ctx.link().callback(|()| Msg::CreateFolder)}
                oncancel={ctx.link().callback(|()| Msg::CancelCreateFolder)}
            />
        }
    }

    /// Send one file to the server to become a recording in the library
    /// alone -- stored, listed, playable, organized, but placed on no lane.
    /// The current folder filter, if any, is where it lands.
    fn import(&mut self, ctx: &Context<Self>, token: u64, file: &web_sys::File, folder: &str) {
        let request = match web_sys::XmlHttpRequest::new() {
            Ok(request) => request,
            Err(error) => {
                self.errors
                    .emit(Error::new(Message::Importing, format!("{error:?}")));
                ctx.link().send_message(Msg::ImportFailed(
                    token,
                    self.l10n.text("err-import-failed").into(),
                ));
                return;
            }
        };

        let url = format!(
            "/tracks/import?name={}&folder={}",
            js_sys::encode_uri_component(&file.name()),
            js_sys::encode_uri_component(folder),
        );

        if let Err(error) = request.open_with_async("POST", &url, true) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed(
                token,
                self.l10n.text("err-import-failed").into(),
            ));
            return;
        }

        let errors = self.errors.clone();
        let fail = ctx.link().clone();
        let l10n = self.l10n.clone();
        let load_l10n = l10n.clone();
        let watching = request.clone();
        let done = ctx
            .link()
            .callback(move |id: Option<RecordingId>| match id {
                Some(id) => Msg::ImportSucceeded(token, id),
                None => Msg::ImportFailed(token, l10n.text("err-import-failed").into()),
            });

        let on_end = Closure::<dyn FnMut()>::new(move || {
            let status = watching.status().unwrap_or(0);

            if !(200..300).contains(&status) {
                errors.emit(Error::bare(import_message(status)));
                fail.send_message(Msg::ImportFailed(
                    token,
                    load_l10n.text(import_message(status).key()).into(),
                ));
                return;
            }

            let id = watching
                .response_text()
                .ok()
                .flatten()
                .and_then(|text| text.parse::<RecordingId>().ok());

            done.emit(id);
        });

        request.set_onloadend(Some(on_end.as_ref().unchecked_ref()));
        request.set_timeout(300_000);
        self.transfers.insert(
            token,
            ImportTransfer {
                request: request.clone(),
                _on_end: on_end,
            },
        );

        if let Err(error) = request.send_with_opt_blob(Some(file)) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed(
                token,
                self.l10n.text("err-import-failed").into(),
            ));
        }
    }

    fn pending_row(&self, ctx: &Context<Self>, pending: &PendingImport) -> Html {
        let token = pending.token;
        let failed = match &pending.stage {
            ImportStage::Failed(problem) => Some(problem.clone()),
            ImportStage::Importing | ImportStage::Awaiting(_) => None,
        };
        let status = if failed.is_some() {
            self.l10n.text("library-import-failed")
        } else {
            self.l10n.text("library-import-pending")
        };

        html! {
            <article class={classes!(class::LIBRARY_CARD, class::LIBRARY_IMPORT_PENDING)} data-test="library-pending-import" data-import-token={token.to_string()} aria-busy={failed.is_none().to_string()}>
                <span class={class::LIBRARY_PENDING_IDENTITY}>
                    <strong data-test="library-pending-name">{&pending.name}</strong>
                    <span class={class::LIBRARY_CARD_META} data-test="library-pending-status" role="status">{status}</span>
                </span>
                <button type="button" class={classes!(sockel::class::BUTTON, failed.is_none().then_some(class::DISABLED))} disabled={failed.is_none()} aria-busy={failed.is_none().to_string()} data-test="library-import-retry" title={self.l10n.text("library-import-retry")} aria-label={self.l10n.text("library-import-retry")} onclick={ctx.link().callback(move |_: MouseEvent| Msg::RetryImport(token))}>
                    {operation_icon("arrow-path", failed.is_none())}
                </button>
                if let Some(problem) = failed {
                        <ProblemMark message={problem} test="library-pending-problem" />
                        <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON)} data-test="library-import-dismiss" title={self.l10n.text("dismiss")} onclick={ctx.link().callback(move |_: MouseEvent| Msg::DismissImport(token))}>
                            <icon name="x-mark" />
                        </button>
                }
            </article>
        }
    }
}

fn reconcile_imports(pending: &mut Vec<PendingImport>, recordings: &[api::LibraryRecording]) {
    let arrived = recordings
        .iter()
        .map(|recording| recording.recording_id)
        .collect::<HashSet<_>>();
    pending.retain(|import| !import_is_reconciled(&import.stage, &arrived));
}

/// A glyph standing in a menu row, turning into the spinner while what it
/// stands for runs.
fn menu_icon(name: &'static str, busy: bool, danger: bool) -> Html {
    html! { <icon name={if busy { "arrow-path" } else { name }} class={classes!(class::MENU_GLYPH, danger.then_some(class::DANGER), busy.then_some(class::LIBRARY_SPINNER))} aria-hidden="true" /> }
}

fn operation_icon(name: &'static str, busy: bool) -> Html {
    html! { <icon name={if busy { "arrow-path" } else { name }} class={classes!(busy.then_some(class::LIBRARY_SPINNER))} aria-hidden="true" /> }
}

fn import_is_reconciled(stage: &ImportStage, arrived: &HashSet<RecordingId>) -> bool {
    match stage {
        ImportStage::Awaiting(id) => arrived.contains(id),
        ImportStage::Importing | ImportStage::Failed(_) => false,
    }
}

fn pending_import_problem(pending: &[PendingImport]) -> Option<AttrValue> {
    pending.iter().rev().find_map(|import| match &import.stage {
        ImportStage::Failed(problem) => Some(problem.clone()),
        ImportStage::Importing | ImportStage::Awaiting(_) => None,
    })
}

fn set_import_problem(slot: &mut Option<AttrValue>, problem: Option<AttrValue>) -> bool {
    if *slot == problem {
        false
    } else {
        *slot = problem;
        true
    }
}

#[cfg(test)]
mod import_feedback_tests {
    use super::*;

    #[test]
    fn a_pending_history_row_keeps_its_identity_through_completion_and_fetch() {
        let mut operation = api::RecordingOperation {
            file: None,
            id: 1,
            recording_id: RecordingId::new(7),
            action: api::RecordingHistoryAction::Rebuilt,
            started: 100,
            progress: None,
            outcome: None,
            detail: None,
        };
        let pending = history_rows(&[], Some(operation.clone()));
        assert_eq!(pending.len(), 1);
        assert!(pending[0].outcome.is_none());
        operation.outcome = Some(api::RecordingHistoryOutcome::Failed);
        let finished = history_rows(&[], Some(operation.clone()));
        assert_eq!(finished[0].key, pending[0].key);
        let stored = api::RecordingHistoryEntry {
            at: 100,
            action: operation.action.clone(),
            outcome: api::RecordingHistoryOutcome::Failed,
            detail: None,
        };
        let fetched = history_rows(&[stored], Some(operation));
        assert_eq!(fetched.len(), 1);
        assert_eq!(fetched[0].key, pending[0].key);
        assert_eq!(
            fetched[0].outcome,
            Some(api::RecordingHistoryOutcome::Failed)
        );
    }

    #[test]
    fn starting_an_operation_does_not_rekey_older_history_rows() {
        let stored = api::RecordingHistoryEntry {
            at: 100,
            action: api::RecordingHistoryAction::Checked,
            outcome: api::RecordingHistoryOutcome::Succeeded,
            detail: None,
        };
        let old = history_rows(&[stored.clone(), stored.clone()], None);
        assert_ne!(old[0].key, old[1].key);
        let operation = api::RecordingOperation {
            file: None,
            id: 2,
            recording_id: RecordingId::new(7),
            action: api::RecordingHistoryAction::Repaired,
            started: 101,
            progress: None,
            outcome: None,
            detail: None,
        };
        let current = history_rows(&[stored.clone(), stored], Some(operation));
        assert_eq!(current[1].key, old[0].key);
        assert_eq!(current[2].key, old[1].key);
    }

    #[test]
    fn library_import_failure_is_visible_and_success_clears_it() {
        let mut problem = None;
        assert!(set_import_problem(
            &mut problem,
            Some(AttrValue::from("Import failed"))
        ));
        assert_eq!(problem.as_deref(), Some("Import failed"));
        assert!(set_import_problem(&mut problem, None));
        assert!(problem.is_none());
    }

    #[test]
    fn repeated_library_import_failures_keep_one_mark() {
        let mut problem = None;
        let message = AttrValue::from("Import failed");
        assert!(set_import_problem(&mut problem, Some(message.clone())));
        assert!(!set_import_problem(&mut problem, Some(message)));
        assert_eq!(problem.as_deref(), Some("Import failed"));
    }

    #[test]
    fn a_pending_import_waits_for_its_authoritative_recording() {
        let id = RecordingId::new(17);
        let stage = ImportStage::Awaiting(id);
        assert!(!import_is_reconciled(&stage, &HashSet::new()));
        assert!(import_is_reconciled(&stage, &HashSet::from([id])));
        assert!(!import_is_reconciled(
            &ImportStage::Failed(AttrValue::from("Import failed")),
            &HashSet::from([id]),
        ));
    }

    #[test]
    fn history_navigation_reacts_once_per_window_revision() {
        let id = RecordingId::new(7);
        assert_eq!(history_target_changed(None, Some((id, 1))), Some(id));
        assert_eq!(history_target_changed(Some((id, 1)), Some((id, 1))), None);
        assert_eq!(
            history_target_changed(Some((id, 1)), Some((id, 2))),
            Some(id)
        );
    }

    #[test]
    fn an_empty_history_still_has_one_page_to_clamp_against() {
        let pages = history_page_count(0, HISTORY_PAGE_SIZE);
        assert_eq!(pages, 1);
        assert_eq!(history_clamp_page(0, pages), 0);
    }

    #[test]
    fn a_full_page_does_not_start_a_second_one() {
        assert_eq!(history_page_count(HISTORY_PAGE_SIZE, HISTORY_PAGE_SIZE), 1);
    }

    #[test]
    fn one_entry_past_a_full_page_opens_a_second_page_of_one() {
        let total = HISTORY_PAGE_SIZE + 1;
        assert_eq!(history_page_count(total, HISTORY_PAGE_SIZE), 2);
        let page = 1;
        let start = page * HISTORY_PAGE_SIZE;
        let end = (start + HISTORY_PAGE_SIZE).min(total);
        assert_eq!(start, HISTORY_PAGE_SIZE);
        assert_eq!(
            end - start,
            1,
            "the final page should hold only the overflow entry"
        );
    }

    #[test]
    fn a_final_partial_page_holds_only_its_remainder() {
        let total = HISTORY_PAGE_SIZE * 2 + 3;
        let pages = history_page_count(total, HISTORY_PAGE_SIZE);
        assert_eq!(pages, 3);
        let last = pages - 1;
        let start = last * HISTORY_PAGE_SIZE;
        let end = (start + HISTORY_PAGE_SIZE).min(total);
        assert_eq!(end - start, 3);
    }

    #[test]
    fn a_page_index_past_the_end_reads_back_as_the_last_real_page() {
        assert_eq!(
            history_clamp_page(5, history_page_count(3, HISTORY_PAGE_SIZE)),
            0,
            "3 entries make exactly one page, so any stale index should land there"
        );
    }

    #[test]
    fn a_new_entry_arriving_does_not_move_a_reader_off_an_older_page() {
        let total_before = HISTORY_PAGE_SIZE * 2 + 5;
        let pages_before = history_page_count(total_before, HISTORY_PAGE_SIZE);
        let page = pages_before - 1;
        assert_eq!(history_clamp_page(page, pages_before), page);

        // A live update adds one more entry at the newest end while the
        // reader is still positioned on an older page; the page they are on
        // must stay valid and stay put, not snap them back to page zero.
        let total_after = total_before + 1;
        let pages_after = history_page_count(total_after, HISTORY_PAGE_SIZE);
        assert_eq!(history_clamp_page(page, pages_after), page);
    }

    #[test]
    fn a_pending_row_reconciles_into_the_completed_list_once_it_finishes() {
        let operation = api::RecordingOperation {
            file: None,
            id: 9,
            recording_id: RecordingId::new(3),
            action: api::RecordingHistoryAction::Checked,
            started: 500,
            progress: None,
            outcome: None,
            detail: None,
        };
        let (pending, completed): (Vec<_>, Vec<_>) = history_rows(&[], Some(operation.clone()))
            .into_iter()
            .partition(|row| row.outcome.is_none());
        assert_eq!(pending.len(), 1);
        assert!(completed.is_empty());

        let mut finished = operation;
        finished.outcome = Some(api::RecordingHistoryOutcome::Succeeded);
        let stored = api::RecordingHistoryEntry {
            at: finished.started,
            action: finished.action.clone(),
            outcome: api::RecordingHistoryOutcome::Succeeded,
            detail: None,
        };
        let (pending, completed): (Vec<_>, Vec<_>) = history_rows(&[stored], Some(finished))
            .into_iter()
            .partition(|row| row.outcome.is_none());
        assert!(
            pending.is_empty(),
            "a finished operation stops pinning above the paginated list"
        );
        assert_eq!(
            completed.len(),
            1,
            "and reconciles into the completed list exactly once"
        );
    }
}

impl Component for Library {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));
        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));
        let (errors, _errors_handle) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        let mut library = Self {
            _operations: global
                .on_recording_operations(ctx.link().callback(|()| Msg::OperationsChanged)),
            _player_loading: global.on_player_loading(ctx.link().callback(|()| Msg::Changed)),
            _folders: global.on_library_folders(ctx.link().callback(|()| Msg::Reread)),
            settling: HashSet::new(),
            settling_folders: HashSet::new(),
            sync_armed: false,
            row_limit: ROWS_FIRST,
            cut_short: Cell::new(false),
            more_armed: false,
            _recordings: global.on_tracks(ctx.link().callback(|_| Msg::RecordingsSynced)),
            _recording_problems: global
                .on_recording_problems(ctx.link().callback(|()| Msg::Changed)),
            global: global.clone(),
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            errors,
            _errors_handle,
            recordings: Rc::new(Vec::new()),
            loading: false,
            load_failed: false,
            history: HashMap::new(),
            loading_history: HashSet::new(),
            dirty_history: HashSet::new(),
            completed_operations: HashMap::new(),
            details: false,
            order: Sort::load("library"),
            details_menu: NodeRef::default(),
            expanded_history: HashSet::new(),
            selected_history: None,
            history_page: HashMap::new(),
            filter: String::new(),
            folder_search: String::new(),
            _explorer: global.on_config(ctx.link().callback(Msg::ExplorerChanged)),
            folder_menu: None,
            editing_folder: None,
            renaming: None,
            rename_text: String::new(),
            created_folders: Vec::new(),
            new_folder: String::new(),
            creating_folder: false,
            root: NodeRef::default(),
            size: SizeWatch::new(),
            narrow: false,
            import_input: NodeRef::default(),
            next_import: 0,
            pending_imports: Vec::new(),
            transfers: HashMap::new(),
            import_problem: None,
            adding_in: None,
            showing_removed: false,
            showing_import_from: false,
            project: None,
            _projects: global.on_projects(ctx.link().callback(|()| Msg::AskProject)),
            confirm_delete: None,
            delete_set: Vec::new(),
            rename_problem: None,
            folder_problem: None,
            move_problem: None,
            rebuilding_peaks: HashSet::new(),
            checking: HashSet::new(),
            checks: HashMap::new(),
            repairing: HashSet::new(),
            confirm_repair: None,
            confirm_repair_loss: None,
            anchors: HashMap::new(),
            more_anchors: HashMap::new(),
            removing: HashSet::new(),
            converting: HashSet::new(),
            revealing: HashSet::new(),
            confirm_remove: None,
            remove_set: Vec::new(),
            selection: Selection::default(),
            folder_picks: Vec::new(),
            confirm_selection: None,
            selection_remove: NodeRef::default(),
            selection_delete: NodeRef::default(),
            confirming_selection: false,
            follow: None,
            land: None,
            relink: None,
            menu: None,
            file_menu: false,
            file_anchor: NodeRef::default(),
        };

        if let Some((id, _)) = library.open_windows.history_of() {
            library.expanded_history.insert(id);
            library.details = true;
            library.selection.only(id);
            library.selected_history = Some(id);
            library.ask_history(ctx, id);
        }
        library.ask(ctx);
        library
            .global
            .current_project(ctx.link().callback(Msg::CurrentProject));
        library
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::RecordingsSynced => {
                if !self.sync_armed {
                    self.sync_armed = true;
                    crate::ui::later(SYNC_AFTER_MS, ctx.link().callback(|()| Msg::SyncRecordings));
                }

                false
            }
            Msg::MoreRows => {
                self.more_armed = false;
                self.row_limit = self.row_limit.saturating_add(ROWS_STEP);
                true
            }
            Msg::SyncRecordings => {
                self.sync_armed = false;
                self.sync_recordings(ctx)
            }
            Msg::OperationsChanged => {
                let ids: Vec<_> = self
                    .expanded_history
                    .iter()
                    .copied()
                    .filter(|id| {
                        self.global.recording_operation(*id).is_some_and(|op| {
                            op.outcome.is_some()
                                && self.completed_operations.insert(*id, op.id) != Some(op.id)
                        })
                    })
                    .collect();
                for id in ids {
                    self.ask_history(ctx, id);
                }
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Reread => {
                if self.loading {
                    return false;
                }
                self.ask(ctx);
                true
            }
            Msg::Recordings(response) => {
                self.loading = false;
                let Some(response) = response else {
                    self.load_failed = true;
                    return true;
                };
                let recordings = Rc::new(response.recordings);
                self.created_folders = response.folders;
                self.settling.clear();
                self.settling_folders.clear();
                reconcile_imports(&mut self.pending_imports, &recordings);
                self.selection
                    .retain(|id| recordings.iter().any(|r| r.recording_id == id));
                let folders = folder_names(
                    recordings.iter().map(|r| r.folder.as_str()),
                    &self.created_folders,
                );
                self.folder_picks.retain(|pick| folders.contains(pick));
                if self.picked_one().is_none() {
                    self.details = false;
                }
                self.recordings = recordings;
                self.sync_explorer();
                for recording in self.recordings.iter() {
                    self.anchors.entry(recording.recording_id).or_default();
                    self.more_anchors.entry(recording.recording_id).or_default();
                }
                if let Some(id) = self.selected_history {
                    self.reveal_recording(id);
                }
                true
            }
            Msg::History(id, response) => {
                self.loading_history.remove(&id);
                if let Some(response) = response {
                    self.history.insert(id, Rc::new(response.entries));
                }
                if self.dirty_history.remove(&id) {
                    self.ask_history(ctx, id);
                }
                true
            }
            Msg::ToggleRecording(id) => {
                self.menu = None;
                self.reveal_recording(id);
                self.follow_details(ctx);
                true
            }
            Msg::AddToPlaylist(id) => {
                self.menu = None;
                self.open_windows.add_recording_to_playlist(id);
                true
            }
            Msg::Sort(order) => {
                self.order = order;
                order.store("library");
                true
            }
            Msg::Details(open) => {
                self.details = open && !self.showing_removed && self.picked_one().is_some();
                self.follow_details(ctx);
                true
            }
            Msg::ShowHistory(id) => {
                self.open_windows.show_history(id);
                false
            }
            Msg::HistoryPage(id, page) => {
                if self.history_page.get(&id) == Some(&page) {
                    return false;
                }
                self.history_page.insert(id, page);
                true
            }
            Msg::BeginRename(id) => {
                self.rename_text = id
                    .and_then(|id| self.recordings.iter().find(|r| r.recording_id == id))
                    .map(|r| recording_name(&self.l10n, r))
                    .unwrap_or_default();
                self.renaming = id;
                self.rename_problem = None;
                true
            }
            Msg::SetRenameText(text) => {
                self.rename_text = text;
                self.rename_problem = None;
                true
            }
            Msg::CommitRename => {
                let Some(id) = self.renaming.take() else {
                    return false;
                };

                let name = self.rename_text.trim().to_owned();

                if self
                    .recordings
                    .iter()
                    .any(|r| r.recording_id == id && recording_name(&self.l10n, r) == name)
                {
                    return true;
                }

                if let Some(refusal) = name_refusal(&name) {
                    self.renaming = Some(id);
                    self.rename_problem = Some(library_refusal(&self.l10n, refusal));
                    return true;
                }

                if self
                    .recordings
                    .iter()
                    .any(|r| r.recording_id == id && r.name != name)
                {
                    ctx.link().send_message(Msg::SetName(id, name));
                }

                true
            }
            Msg::SetName(id, name) => {
                let sent = name.clone();
                self.global.rename_recording(
                    id,
                    name.clone(),
                    ctx.link().callback(move |refusal| match refusal {
                        Some(refusal) => Msg::NameRefused(id, sent.clone(), refusal),
                        None => Msg::Reread,
                    }),
                );
                self.settling.insert(id);
                self.edit(id, |r| r.name = name);
                true
            }
            Msg::NameRefused(id, name, refusal) => {
                self.renaming = Some(id);
                self.rename_text = name;
                self.rename_problem = Some(library_refusal(&self.l10n, refusal));
                self.ask(ctx);
                true
            }
            Msg::MoveRefused(refusal) => {
                self.move_problem = Some(library_refusal(&self.l10n, refusal));
                self.ask(ctx);
                true
            }
            Msg::FolderAnswered(text, editing, refusal) => {
                if let Some(refusal) = refusal {
                    self.creating_folder = true;
                    self.editing_folder = editing;
                    self.new_folder = text;
                    self.folder_problem = Some(library_refusal(&self.l10n, refusal));
                }
                self.ask(ctx);
                true
            }
            Msg::Pick(id, toggle, extend) => {
                if !toggle && !extend {
                    self.folder_picks.clear();
                }
                let shown = self.shown();
                self.selection.press(id, toggle, extend, &shown);
                self.publish_explorer();
                self.follow_details(ctx);
                true
            }
            Msg::PickAll => {
                let shown = self.shown();
                self.selection.all(&shown);
                self.publish_explorer();
                true
            }
            Msg::ClearPicks => {
                self.selection.clear();
                self.folder_picks.clear();
                self.publish_explorer();
                true
            }
            Msg::FileMany(ids, folder) => {
                self.follow = ids.first().copied();
                self.row_limit = usize::MAX;
                ctx.link().send_message_batch(
                    ids.into_iter()
                        .map(|id| Msg::SetFolder(id, folder.clone()))
                        .collect(),
                );
                false
            }
            Msg::RemoveMany => {
                let ids = std::mem::take(&mut self.remove_set);
                ctx.link()
                    .send_message_batch(ids.into_iter().map(Msg::RemoveRecording).collect());
                self.confirm_remove = None;
                true
            }
            Msg::SetFolder(id, folder) => {
                if self
                    .recordings
                    .iter()
                    .any(|r| r.recording_id == id && r.folder == folder)
                {
                    return false;
                }

                self.created_folders = self.folders();
                self.move_problem = None;
                self.global
                    .set_recording_folder(id, folder.clone(), ctx.link().callback(moved));
                self.settling.insert(id);
                self.settling_folders.insert(folder.clone());
                if let Some(from) = self.recordings.iter().find(|r| r.recording_id == id) {
                    self.settling_folders.insert(from.folder.clone());
                }
                self.edit(id, |r| r.folder = folder);
                true
            }
            Msg::ToggleFolder(folder) => {
                self.folder_picks.clear();
                let from = self.filter.clone();
                self.open_folder(folder);
                self.land = landing(&from, &self.filter).or(self.land.take());
                true
            }
            Msg::ChooseSearch(choice) => {
                self.choose_search(choice);
                true
            }
            Msg::SetFolderSearch(search) => {
                self.folder_search = search;
                self.publish_explorer();
                true
            }
            Msg::ExplorerChanged(change) => match change {
                Change::All => self.sync_explorer(),
                Change::One(key) if key == explorer_key(api::ConfigField::Library) => {
                    self.sync_explorer()
                }
                Change::One(_) => false,
            },
            Msg::FolderMenu(menu) => {
                self.menu = None;
                self.folder_menu = menu;
                true
            }
            Msg::EditFolder(folder) => {
                self.folder_menu = None;
                self.new_folder = folder
                    .rsplit_once('/')
                    .map_or(folder.as_str(), |(_, name)| name)
                    .to_owned();
                self.editing_folder = Some(folder);
                self.creating_folder = true;
                self.folder_problem = None;
                true
            }
            Msg::SetNewFolder(folder) => {
                self.new_folder = folder;
                self.folder_problem = None;
                true
            }
            Msg::BeginCreateFolder => {
                self.new_folder.clear();
                self.editing_folder = None;
                self.adding_in = Some(self.filter.clone());
                self.creating_folder = true;
                self.folder_problem = None;
                true
            }
            Msg::ShowRemoved(showing) => {
                self.showing_removed = showing;
                self.showing_import_from = false;
                if showing {
                    self.details = false;
                }
                if !showing {
                    self.ask(ctx);
                }
                true
            }
            Msg::MoveFolders(folders, into) => {
                let inside = |folder: &str, of: &str| {
                    folder
                        .strip_prefix(of)
                        .is_some_and(|rest| rest.starts_with('/'))
                };

                let roots = folders
                    .iter()
                    .filter(|folder| !folders.iter().any(|of| inside(folder, of)))
                    .collect::<Vec<_>>();

                if roots
                    .iter()
                    .any(|root| **root == into || inside(&into, root))
                {
                    self.move_problem =
                        Some(library_refusal(&self.l10n, api::LibraryRefusal::Inside));
                    return true;
                }

                let known = self.folders();
                self.move_problem = None;
                self.folder_picks.clear();

                for root in roots {
                    let name = root
                        .rsplit_once('/')
                        .map_or(root.as_str(), |(_, name)| name);
                    let to = if into.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{into}/{name}")
                    };

                    if to == *root {
                        continue;
                    }

                    if known.contains(&to) {
                        self.move_problem =
                            Some(library_refusal(&self.l10n, api::LibraryRefusal::Exists));
                        continue;
                    }

                    self.settling_folders.insert(into.clone());
                    self.global.move_library_folder(
                        root.clone(),
                        into.clone(),
                        ctx.link().callback(moved),
                    );
                }

                true
            }
            Msg::PickFolder(folder) => {
                if let Some(at) = self.folder_picks.iter().position(|p| *p == folder) {
                    self.folder_picks.remove(at);
                } else {
                    self.folder_picks.push(folder);
                }
                true
            }
            Msg::CancelSelection => {
                self.confirm_selection = None;
                self.confirming_selection = false;
                true
            }
            Msg::RemoveSelection(contents) => {
                let (roots, recordings) = self.selection_reach();
                self.confirm_selection = None;
                self.confirming_selection = false;
                self.folder_picks.clear();
                self.selection.clear();
                self.publish_explorer();
                let mut messages = roots
                    .into_iter()
                    .map(|folder| Msg::RemoveFolder(folder, contents))
                    .collect::<Vec<_>>();

                if contents == api::FolderContents::Delete {
                    self.delete_set = recordings;
                    messages.push(Msg::DeleteMany);
                } else {
                    self.remove_set = recordings;
                    messages.push(Msg::RemoveMany);
                }

                ctx.link().send_message_batch(messages);
                true
            }
            Msg::ArmDeleteSelected if !self.folder_picks.is_empty() => {
                self.menu = None;
                self.confirm_selection = Some(api::FolderContents::Delete);
                self.confirming_selection = true;
                true
            }
            Msg::ArmRemoveSelected if !self.folder_picks.is_empty() => {
                self.menu = None;
                self.confirm_selection = Some(api::FolderContents::Trash);
                self.confirming_selection = true;
                true
            }
            Msg::ArmDeleteSelected => {
                self.menu = None;
                self.delete_set = self.selection.picked().to_vec();
                self.confirm_delete = self.delete_set.first().copied();
                self.confirming_selection = true;
                true
            }
            Msg::ArmDelete(id) => {
                self.confirming_selection = false;
                self.menu = None;
                self.delete_set = id
                    .map(|id| self.selection.acting_on(id))
                    .unwrap_or_default();
                self.confirm_delete = id;
                true
            }
            Msg::DeleteMany => {
                self.confirm_delete = None;
                for id in std::mem::take(&mut self.delete_set) {
                    if self.busy(id) {
                        continue;
                    }
                    self.removing.insert(id);
                    self.global.delete_recording(
                        id,
                        ctx.link()
                            .callback(move |response| Msg::Deleted(id, response)),
                    );
                }
                true
            }
            Msg::Deleted(id, response) => {
                self.removing.remove(&id);
                if let Some(refusal) = response.refusal {
                    self.errors.emit(Error::new(
                        Message::RemovingRetiredTake,
                        format!("The desk would not delete this recording: {refusal:?}"),
                    ));
                }
                self.ask(ctx);
                true
            }
            Msg::BeginAddFolder(parent) => {
                self.new_folder.clear();
                self.editing_folder = None;
                self.adding_in = Some(parent);
                self.creating_folder = true;
                self.folder_problem = None;
                true
            }
            Msg::CancelCreateFolder => {
                self.creating_folder = false;
                self.editing_folder = None;
                self.adding_in = None;
                self.new_folder.clear();
                self.folder_problem = None;
                true
            }
            Msg::CreateFolder => {
                let text = self.new_folder.trim().to_string();
                let folder = self.new_folder_path(&text);
                if !valid_folder_name(&folder, self.editing_folder.as_deref(), &self.folders()) {
                    return false;
                }
                let refused = match self.editing_folder {
                    Some(_) => folder_name_refusal(&text),
                    None => None,
                };
                if let Some(refusal) = refused.or_else(|| folder_refusal(&folder)) {
                    self.folder_problem = Some(library_refusal(&self.l10n, refusal));
                    return true;
                }
                if let Some(old) = self.editing_folder.take() {
                    ctx.link()
                        .send_message(Msg::RenameFolder(old, folder.clone()));
                } else {
                    self.created_folders.push(folder.clone());
                    self.settling_folders.insert(folder.clone());
                    let sent = folder.clone();
                    self.global.create_library_folder(
                        folder,
                        ctx.link().callback(move |refusal| {
                            Msg::FolderAnswered(sent.clone(), None, refusal)
                        }),
                    );
                }
                self.new_folder.clear();
                self.creating_folder = false;
                self.adding_in = None;
                self.folder_problem = None;
                true
            }
            Msg::RenameFolder(old, new) => {
                let old = old.trim().to_string();
                let new = new.trim().to_string();
                if old.is_empty()
                    || new.is_empty()
                    || old == new
                    || self.folders().iter().any(|folder| folder == &new)
                {
                    return false;
                }
                let name = new.rsplit_once('/').map_or(new.as_str(), |(_, name)| name);
                let sent = name.to_owned();
                let editing = old.clone();
                self.settling_folders.insert(new.clone());
                self.global.rename_library_folder(
                    old.clone(),
                    name.to_owned(),
                    ctx.link().callback(move |refusal| {
                        Msg::FolderAnswered(sent.clone(), Some(editing.clone()), refusal)
                    }),
                );
                let moved = |folder: &str| {
                    (folder == old).then(|| new.clone()).or_else(|| {
                        folder
                            .strip_prefix(&format!("{old}/"))
                            .map(|rest| format!("{new}/{rest}"))
                    })
                };
                for recording in self
                    .recordings
                    .iter()
                    .filter_map(|recording| {
                        moved(&recording.folder).map(|to| (recording.recording_id, to))
                    })
                    .collect::<Vec<_>>()
                {
                    let (id, to) = recording;
                    self.edit(id, |recording| recording.folder = to);
                }
                for pending in &mut self.pending_imports {
                    if let Some(to) = moved(&pending.folder) {
                        pending.folder = to;
                    }
                }
                for folder in &mut self.created_folders {
                    if let Some(to) = moved(folder) {
                        *folder = to;
                    }
                }
                if let Some(to) = moved(&self.filter) {
                    self.open_folder(to);
                }
                true
            }
            Msg::RemoveFolder(folder, contents) => {
                self.folder_menu = None;
                let folder = folder.trim().to_string();
                if folder.is_empty() {
                    return false;
                }
                let parent = folder
                    .rsplit_once('/')
                    .map_or(String::new(), |(parent, _)| parent.to_owned());
                self.global.remove_library_folder(
                    folder.clone(),
                    contents,
                    ctx.link()
                        .callback(|refusal: Option<api::LibraryRefusal>| match refusal {
                            Some(refusal) => Msg::MoveRefused(refusal),
                            None => Msg::Reread,
                        }),
                );
                let inside = format!("{folder}/");
                self.created_folders
                    .retain(|existing| existing != &folder && !existing.starts_with(&inside));
                if self.filter == folder || self.filter.starts_with(&inside) {
                    self.open_folder(parent);
                }
                true
            }
            Msg::SetWidth(width) => {
                let narrow = width < NARROW_BELOW;

                if narrow == self.narrow {
                    return false;
                }

                self.narrow = narrow;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                if let Some(id) = history_target_changed(
                    self.open_windows.history_of(),
                    open_windows.history_of(),
                ) {
                    self.expanded_history.insert(id);
                    self.reveal_recording(id);
                    self.selected_history = Some(id);
                    self.ask_history(ctx, id);
                }
                self.open_windows = open_windows;
                true
            }
            Msg::Play(id) => {
                self.menu = None;
                self.open_windows.play_recording(id);
                true
            }
            Msg::Menu(menu) => {
                self.folder_menu = None;
                self.menu = menu;
                true
            }
            Msg::FileMenu(open) => {
                self.file_menu = open;
                true
            }
            Msg::ShowImportFrom(showing) => {
                self.showing_import_from = showing;
                self.selection.clear();
                self.details = false;
                true
            }
            Msg::AskProject => {
                self.global
                    .current_project(ctx.link().callback(Msg::CurrentProject));
                false
            }
            Msg::CurrentProject(project) => {
                if self.project == project {
                    return false;
                }

                self.project = project;
                self.showing_import_from = false;
                true
            }
            Msg::Reveal(id) => {
                if !self.revealing.insert(id) {
                    return false;
                }
                self.global.reveal_take_with_callback(
                    id,
                    ctx.link().callback(move |()| Msg::Revealed(id)),
                );
                true
            }
            Msg::Revealed(id) => self.revealing.remove(&id),
            Msg::Import => {
                if let Some(input) = self.import_input.cast::<HtmlInputElement>() {
                    input.set_value("");
                    input.click();
                }
                false
            }
            Msg::Imported => {
                let Some(input) = self.import_input.cast::<HtmlInputElement>() else {
                    return false;
                };

                let Some(files) = input.files() else {
                    return false;
                };

                ctx.link().send_message(Msg::ImportFiles(
                    (0..files.length())
                        .filter_map(|index| files.get(index))
                        .collect(),
                    self.filter.clone(),
                ));
                false
            }
            Msg::ImportFiles(files, folder) => {
                for file in files {
                    let token = self.next_import;
                    self.next_import = self.next_import.wrapping_add(1);
                    self.pending_imports.push(PendingImport {
                        token,
                        name: file.name(),
                        file: file.clone(),
                        folder: folder.clone(),
                        stage: ImportStage::Importing,
                    });
                    self.import(ctx, token, &file, &folder);
                }

                true
            }
            Msg::ImportSucceeded(token, id) => {
                self.transfers.remove(&token);
                if let Some(pending) = self
                    .pending_imports
                    .iter_mut()
                    .find(|pending| pending.token == token)
                {
                    pending.stage = ImportStage::Awaiting(id);
                }
                set_import_problem(
                    &mut self.import_problem,
                    pending_import_problem(&self.pending_imports),
                );

                self.ask(ctx);
                true
            }
            Msg::ImportFailed(token, problem) => {
                self.transfers.remove(&token);
                if let Some(pending) = self
                    .pending_imports
                    .iter_mut()
                    .find(|pending| pending.token == token)
                {
                    pending.stage = ImportStage::Failed(problem.clone());
                }
                set_import_problem(&mut self.import_problem, Some(problem));
                true
            }
            Msg::RetryImport(token) => {
                let Some(pending) = self
                    .pending_imports
                    .iter_mut()
                    .find(|pending| pending.token == token)
                else {
                    return false;
                };
                if !matches!(pending.stage, ImportStage::Failed(_)) {
                    return false;
                }
                pending.stage = ImportStage::Importing;
                let file = pending.file.clone();
                let folder = pending.folder.clone();
                set_import_problem(
                    &mut self.import_problem,
                    pending_import_problem(&self.pending_imports),
                );
                self.import(ctx, token, &file, &folder);
                true
            }
            Msg::DismissImport(token) => {
                let before = self.pending_imports.len();
                self.pending_imports
                    .retain(|pending| pending.token != token);
                set_import_problem(
                    &mut self.import_problem,
                    pending_import_problem(&self.pending_imports),
                );
                before != self.pending_imports.len()
            }
            Msg::RebuildPeaks(id) => {
                if self.busy(id) {
                    return false;
                }
                self.rebuilding_peaks.insert(id);

                let link = ctx.link().clone();
                self.global.rebuild_peaks(
                    id,
                    link.callback(move |response| Msg::PeaksRebuilt(id, response)),
                );

                true
            }
            Msg::PeaksRebuilt(id, response) => {
                self.rebuilding_peaks.remove(&id);
                if !self.global.rebuild_response_is_current(id, &response) {
                    return true;
                }
                self.ask_history(ctx, id);

                if !response.rebuilt {
                    let message = self.rebuild_refusal_text(response.refusal).to_string();

                    if self
                        .global
                        .report_recording_refusal(id, response.refusal, message.clone())
                    {
                        self.errors
                            .emit(Error::new(Message::RebuildingPeaks, message));
                    }

                    return true;
                }

                self.global.clear_recording_problem(id);
                true
            }
            Msg::Check(id) => {
                if self.busy(id) {
                    return false;
                }
                self.checking.insert(id);

                let link = ctx.link().clone();
                self.global.check_recording(
                    id,
                    link.callback(move |response| Msg::Checked(id, response)),
                );

                true
            }
            Msg::Checked(id, response) => {
                self.checking.remove(&id);
                if !self
                    .global
                    .recording_response_is_current(id, response.operation_id)
                {
                    return true;
                }
                self.reveal_recording(id);
                self.menu = None;
                self.ask_history(ctx, id);

                if !response.checked {
                    let message = self.check_refusal_text(response.refusal).to_string();

                    if self
                        .global
                        .report_recording_refusal(id, response.refusal, message.clone())
                    {
                        self.errors
                            .emit(Error::new(Message::CheckingRecording, message));
                    }

                    return true;
                }

                self.global.clear_recording_problem(id);
                if !response.issues.is_empty() {
                    self.expanded_history.insert(id);
                }
                self.checks.insert(id, response);
                true
            }
            Msg::ArmRepair(id) => {
                self.menu = None;
                if let Some(id) = id {
                    self.reveal_recording(id);
                }
                self.confirm_repair = id;
                true
            }
            Msg::Repair(id) => {
                self.confirm_repair = None;

                if self.busy(id) {
                    return false;
                }
                self.repairing.insert(id);
                self.reveal_recording(id);

                let link = ctx.link().clone();
                self.global.repair_recording(
                    id,
                    None,
                    link.callback(move |response| Msg::Repaired(id, response)),
                );

                true
            }
            Msg::ArmRepairLoss(id) => {
                self.menu = None;
                if let Some(id) = id {
                    self.reveal_recording(id);
                }
                self.confirm_repair_loss = id;
                true
            }
            Msg::RepairWithLoss(id) => {
                self.confirm_repair_loss = None;

                if self.busy(id) {
                    return false;
                }

                let Some((_, _, token)) = self.checks.get(&id).and_then(loss_preview) else {
                    return false;
                };

                self.repairing.insert(id);
                self.reveal_recording(id);

                let link = ctx.link().clone();
                self.global.repair_recording(
                    id,
                    Some(token),
                    link.callback(move |response| Msg::Repaired(id, response)),
                );

                true
            }
            Msg::Repaired(id, response) => {
                self.repairing.remove(&id);
                if !self
                    .global
                    .recording_response_is_current(id, response.operation_id)
                {
                    return true;
                }
                self.checks.remove(&id);
                self.ask_history(ctx, id);

                let refusal = match (response.file, response.waveform) {
                    (api::FileOutcome::Refused(reason), _) => Some(reason),
                    (_, api::WaveformOutcome::Refused(reason)) => Some(reason),
                    _ => None,
                };

                if let Some(reason) = refusal {
                    let message = self.repair_refusal_text(reason).to_string();

                    if self
                        .global
                        .report_recording_refusal(id, Some(reason), message.clone())
                    {
                        self.errors
                            .emit(Error::new(Message::RepairingRecording, message));
                    }
                } else {
                    self.global.clear_recording_problem(id);
                }

                self.ask(ctx);
                true
            }
            Msg::ArmRemoveSelected => {
                self.menu = None;
                self.remove_set = self.selection.picked().to_vec();
                self.confirm_remove = self.remove_set.first().copied();
                self.confirming_selection = true;
                true
            }
            Msg::ArmRemove(id) => {
                self.confirming_selection = false;
                self.remove_set = id
                    .map(|id| self.selection.acting_on(id))
                    .unwrap_or_default();
                self.confirm_remove = id;
                true
            }
            Msg::BeginRelink(id) => {
                self.menu = None;

                if let Some(id) = id {
                    self.reveal_recording(id);
                }

                self.relink = id.map(|id| Relink {
                    id,
                    path: String::new(),
                    busy: false,
                    problem: None,
                    length: None,
                    focus: true,
                });
                true
            }
            Msg::SetRelinkPath(path) => {
                let Some(relink) = &mut self.relink else {
                    return false;
                };

                relink.path = path;
                relink.problem = None;
                relink.length = None;
                true
            }
            Msg::Relink(id) => self.send_relink(ctx, id, false),
            Msg::AcceptRelink(id) => self.send_relink(ctx, id, true),
            Msg::Relinked(id, response) => {
                let Some(relink) = self.relink.as_mut().filter(|r| r.id == id) else {
                    if response.relinked {
                        self.ask(ctx);
                    }
                    return false;
                };

                relink.busy = false;

                if response.relinked {
                    self.relink = None;
                    self.global.clear_synced_recording_problem(id);
                    self.global.clear_recording_problem(id);
                    self.ask_history(ctx, id);
                    self.ask(ctx);
                    return true;
                }

                if response.refusal.is_none() && response.length.is_some() {
                    relink.length = response.length;
                    return true;
                }

                let problem = self.relink_refusal_text(response.refusal);

                if let Some(relink) = &mut self.relink {
                    relink.length = None;
                    relink.problem = Some(problem);
                }

                true
            }
            Msg::Convert(id) => {
                if self.busy(id) {
                    return false;
                }
                self.converting.insert(id);

                let link = ctx.link().clone();
                self.global.convert_recording(
                    id,
                    api::RecordingFormat::Flac,
                    link.callback(move |response| Msg::Converted(id, response)),
                );

                true
            }
            Msg::Converted(id, response) => {
                self.converting.remove(&id);
                self.menu = None;
                self.ask_history(ctx, id);

                if !response.converted {
                    let message = match response.too_loud {
                        true => self.l10n.text("library-convert-refused-too-loud").into(),
                        false => self.convert_refusal_text(response.refusal),
                    }
                    .to_string();

                    if self
                        .global
                        .report_recording_refusal(id, response.refusal, message.clone())
                    {
                        self.errors
                            .emit(Error::new(Message::ConvertingRecording, message));
                    }

                    if response.too_loud {
                        self.ask(ctx);
                    }

                    return true;
                }

                self.ask(ctx);
                true
            }
            Msg::RemoveRecording(id) => {
                self.confirm_remove = None;

                if self.busy(id) {
                    return false;
                }
                self.removing.insert(id);
                self.reveal_recording(id);

                let link = ctx.link().clone();
                self.global.remove_recording(
                    id,
                    link.callback(move |response| Msg::Removed(id, response)),
                );

                true
            }
            Msg::Removed(id, response) => {
                self.removing.remove(&id);
                self.menu = None;

                if !response.removed {
                    let message = self.remove_refusal_text(response.refusal).to_string();

                    if self.global.report_recording_problem(id, message.clone()) {
                        self.errors
                            .emit(Error::new(Message::RemovingRecording, message));
                    }

                    return true;
                }

                // The server's update is attributed to this request and is
                // therefore not broadcast back to this socket. Mark the
                // recording locally so takes on this desk immediately show
                // that its audio now lives in the retired list.
                self.global.report_recording_problem(
                    id,
                    self.l10n.text("tracks-take-recording-removed").to_string(),
                );
                self.ask(ctx);
                true
            }
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if self.cut_short.take() && !self.more_armed {
            self.more_armed = true;
            crate::ui::later(0, ctx.link().callback(|()| Msg::MoreRows));
        }

        if let Some(id) = self.follow.take()
            && let Some(root) = self.root.cast::<web_sys::Element>()
        {
            follow_item(&root, &format!("[data-recording-id='{id}']"));
        }

        if let Some(landing) = self.land.take()
            && let Some(root) = self.root.cast::<web_sys::Element>()
        {
            land(
                &root,
                ".livemix-library-browser",
                "[data-test='library-parent']",
                &landing,
            );
        }

        self.size
            .measure(&self.root, ctx.link().callback(Msg::SetWidth));

        if let Some(relink) = self.relink.as_mut().filter(|r| r.focus)
            && let Some(root) = self.root.cast::<HtmlElement>()
            && let Ok(Some(input)) = root.query_selector("[data-test='library-relink-path']")
            && let Ok(input) = input.dyn_into::<HtmlInputElement>()
        {
            _ = input.focus();
            relink.focus = false;
        }

        if let Some(id) = self.selected_history
            && let Some(root) = self.root.cast::<HtmlElement>()
            && let Ok(Some(row)) = root.query_selector(&format!("[data-recording-id='{id}']"))
            && let Ok(row) = row.dyn_into::<HtmlElement>()
        {
            row.scroll_into_view();
            _ = row.focus();
            self.selected_history = None;
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let shown = self.ordered();
        let selection_busy = self.selection.picked().iter().any(|id| self.busy(*id));
        let escape_clears = self.picked_total() > 0
            && self.menu.is_none()
            && self.confirm_remove.is_none()
            && self.confirm_delete.is_none()
            && self.renaming.is_none();
        let onlistkey = link.batch_callback(move |event: KeyboardEvent| {
            if is_typing(event.target()) {
                return None;
            }

            match event.key().as_str() {
                "a" | "A" if event.ctrl_key() || event.meta_key() => {
                    event.prevent_default();
                    Some(Msg::PickAll)
                }
                "Escape" if escape_clears => {
                    event.prevent_default();
                    event.stop_propagation();
                    Some(Msg::ClearPicks)
                }
                _ => None,
            }
        });
        let shown_pending = self.pending_imports.iter().collect::<Vec<_>>();
        // The selection bar stands below the list: a row's first press brings
        // it up, and above the list it would move the row out from under a
        // double-click's second press.
        html! {
            <div class={classes!(stack(Gap::Tight), class::LIBRARY_PAGE, self.narrow.then_some(class::NARROW))} ref={self.root.clone()}>
                {self.command_bar(ctx)}
                <input ref={self.import_input.clone()} type="file" class={class::OFFSCREEN} accept="audio/wav,audio/x-wav,.wav,audio/flac,.flac,.lmid" multiple=true data-test="library-import-file" onchange={link.callback(|_: Event| Msg::Imported)} />
                if self.creating_folder && self.editing_folder.is_none() && self.adding_in.is_none() { {self.folder_editor(ctx)} }
                if !self.showing_import_from { {self.scope_head()} }
                if !self.showing_import_from { <ExplorerNav test="library" narrow={self.narrow} flush=true onimport={link.callback(|(files, folder)| Msg::ImportFiles(files, folder))} carries={CARRIES} onfile={link.callback(|(carried, folder): (String, String)| Msg::FileMany(uncarried(&carried), folder))} folder={self.filter.clone()} search={self.folder_search.clone()} folders={self.folders()} contents={self.recordings.iter().map(|recording| ExplorerSearchContent { id: recording.recording_id.to_string(), name: recording_name(&self.l10n, recording), search: format!("{} {}", recording_name(&self.l10n, recording), recording.name), folder: recording.folder.clone() }).collect::<Vec<_>>()} onopen={link.callback(Msg::ToggleFolder)} onchoose={link.callback(Msg::ChooseSearch)} onsearch={link.callback(Msg::SetFolderSearch)} /> }
                <div class={class::LIBRARY_LIST} onclick={link.batch_callback(|event: MouseEvent| {
                        let on_item = event
                            .target()
                            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                            .is_some_and(|target| {
                                target
                                    .closest("[data-row], button, input, menu, .livemix-name-editor")
                                    .ok()
                                    .flatten()
                                    .is_some()
                            });
                        (!on_item).then_some(Msg::ClearPicks)
                    })}>
                    if let Some(problem) = &self.import_problem {
                        <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::LIBRARY_IMPORT_ALERT)}>
                            <ProblemMark message={problem.clone()} test="library-import-problem" />
                            <span>{self.l10n.text("library-import-problem-summary")}</span>
                        </div>
                    }
                    if let Some(problem) = &self.move_problem {
                        <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::LIBRARY_IMPORT_ALERT)} role="alert" data-test="library-move-problem">
                            <span>{self.l10n.text("library-move-problem-summary")}{" "}{problem.clone()}</span>
                        </div>
                    }
                    if !self.showing_removed && !self.showing_import_from && !self.recordings.is_empty() {
                        <SortHeader
                            test="library"
                            lead={SortLead::PressNested}
                            sort={self.order}
                            modified={self.l10n.text("library-column-modified")}
                            size={self.l10n.text("library-column-length")}
                            onsort={link.callback(Msg::Sort)}
                        />
                    }
                    <div class={class::LIBRARY_BROWSER} data-test="library-table" data-rows="" onkeydown={onlistkey.clone()}>
                        if self.showing_import_from {
                            <LibraryImport
                                onback={link.callback(|()| Msg::ShowImportFrom(false))}
                                onimported={link.callback(|()| Msg::Reread)}
                            />
                        } else if self.showing_removed {
                            <LibraryRemoved
                                onback={link.callback(|()| Msg::ShowRemoved(false))}
                                onchanged={link.callback(|()| Msg::Reread)}
                            />
                        } else if self.load_failed {
                            <p class={class::LIBRARY_EMPTY} role="alert">{self.l10n.text("library-load-failed")}</p>
                        } else if self.loading && self.recordings.is_empty() && self.pending_imports.is_empty() {
                            <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::LIBRARY_EMPTY)} role="status" data-test="library-loading">
                                <icon name="arrow-path" class={classes!(class::HINT, class::LIBRARY_SPINNER)} aria-hidden="true" />
                                {self.l10n.text("library-loading")}
                            </div>
                        } else if shown.is_empty() && shown_pending.is_empty() && self.folders().is_empty() && !self.creating_folder {
                            <div class={class::LIBRARY_EMPTY_STATE} data-test="library-none">
                                <icon name="musical-note" />
                                <strong>{self.l10n.text("library-none")}</strong>
                                <span>{self.l10n.text("library-empty-hint")}</span>
                            </div>
                        } else {
                            {for self.browser_folders(ctx, &shown, &shown_pending)}
                        }
                    </div>
                </div>
                {self.details_dialog(ctx)}
                if !self.showing_removed && self.picked_total() > 0 {
                    {SelectionBar {
                        test: AttrValue::from("library-selection"),
                        count_test: AttrValue::from("library-selection-count"),
                        count: AttrValue::from(self.l10n.msg("selection-count", &args([("count", self.picked_total())]))),
                        inset: false,
                        actions: html! {
                            <>
                                <button ref={self.selection_remove.clone()} type="button" class={classes!(sockel::class::BUTTON, sockel::class::DANGER, class::BAR_ACTION, selection_busy.then_some(class::DISABLED))} data-test="library-remove-selected" title={self.l10n.text("library-selection-remove-hint")} disabled={selection_busy} onclick={link.callback(|_: MouseEvent| Msg::ArmRemoveSelected)}>
                                    <icon name="trash" aria-hidden="true" /><span>{self.l10n.text("library-remove")}</span>
                                </button>
                                <button ref={self.selection_delete.clone()} type="button" class={classes!(sockel::class::BUTTON, sockel::class::DANGER, class::BAR_ACTION, selection_busy.then_some(class::DISABLED))} data-test="library-delete-selected" title={self.l10n.text("library-selection-delete-hint")} disabled={selection_busy} onclick={link.callback(|_: MouseEvent| Msg::ArmDeleteSelected)}>
                                    <icon name="x-circle" aria-hidden="true" /><span>{self.l10n.text("library-delete")}</span>
                                </button>
                            </>
                        },
                    }.render(onlistkey)}
                }
                {self.card_menu(ctx)}
                {self.folder_menu(ctx)}
                {self.selection_confirm(ctx)}
            </div>
        }
    }
}
