//! **Every recording the desk holds**, browsed apart from the takes laid on
//! the timeline: several takes can share one recording after a split, so the
//! timeline's own list is never the complete one.
//!
//! Fetched once, on open, rather than kept live: nothing here needs to notice
//! a recording another browser is renaming while this window is open, and a
//! plain request keeps this window out of the reactive event path every other
//! one of them rides.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::RecordingId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{DragEvent, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::{Confirm, TextInput, track_name, when};
use crate::ctx::link_ctx;
use crate::error::{Error, ErrorSink, Message, import_message};
use crate::l10n::{L10n, args};
use crate::state::recording_player_target;
use crate::ui::{ContextMenu, MenuItem, OpenWindows, ProblemMark, SizeWatch};

/// Below this, the entity table's columns cannot hold what they are asked to
/// any more, and read a row down instead of across. A docked library is
/// commonly narrower than this: right-docked windows default to a fifth or so
/// of the workspace.
const NARROW_BELOW: f64 = 30.0 * 16.0;

fn history_target_changed(
    previous: Option<(RecordingId, u64)>,
    current: Option<(RecordingId, u64)>,
) -> Option<RecordingId> {
    current.and_then(|(id, revision)| {
        (previous.is_none_or(|(_, old_revision)| old_revision != revision)).then_some(id)
    })
}

pub(crate) enum Msg {
    SetL10n(L10n),
    Recordings(Rc<Vec<api::LibraryRecording>>),
    History(RecordingId, Rc<Vec<api::RecordingHistoryEntry>>),
    ShowHistory(RecordingId),
    SetName(RecordingId, String),
    SetFolder(RecordingId, String),
    SetFilter(String),
    SetNewFolder(String),
    BeginCreateFolder,
    CancelCreateFolder,
    CreateFolder,
    RenameFolder(String, String),
    RemoveFolder(String),
    SetWidth(f64),
    SetOpenWindows(OpenWindows),
    Play(RecordingId),
    Import,
    Imported,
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
    Repaired(RecordingId, api::RepairRecordingResponse),
    ArmRemove(Option<RecordingId>),
    RemoveRecording(RecordingId),
    Removed(RecordingId, api::RemoveRecordingResponse),
    Menu(Option<(RecordingId, (f64, f64))>),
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

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct Library {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    errors: ErrorSink,
    _errors_handle: Option<ContextHandle<ErrorSink>>,
    recordings: Rc<Vec<api::LibraryRecording>>,
    history: HashMap<RecordingId, Rc<Vec<api::RecordingHistoryEntry>>>,
    expanded_history: HashSet<RecordingId>,
    selected_history: Option<RecordingId>,
    filter: String,
    created_folders: Vec<String>,
    new_folder: String,
    creating_folder: bool,
    root: NodeRef,
    size: SizeWatch,
    narrow: bool,
    import_input: NodeRef,
    next_import: u64,
    pending_imports: Vec<PendingImport>,
    import_problem: Option<AttrValue>,
    rebuilding_peaks: HashSet<RecordingId>,
    checking: HashSet<RecordingId>,
    checks: HashMap<RecordingId, api::CheckRecordingResponse>,
    repairing: HashSet<RecordingId>,
    confirm_repair: Option<RecordingId>,
    repair_anchor: NodeRef,
    removing: HashSet<RecordingId>,
    confirm_remove: Option<RecordingId>,
    remove_anchor: NodeRef,
    menu: Option<(RecordingId, (f64, f64))>,
}

impl Library {
    fn ask(&self, ctx: &Context<Self>) {
        let on_recordings = ctx
            .link()
            .callback(|response: api::LibraryRecordingsResponse| {
                Msg::Recordings(Rc::new(response.recordings))
            });

        self.global.library_recordings(on_recordings);
    }

    fn ask_history(&self, ctx: &Context<Self>, id: RecordingId) {
        let callback = ctx
            .link()
            .callback(move |response: api::RecordingHistoryResponse| {
                Msg::History(id, Rc::new(response.entries))
            });
        self.global.recording_history(id, callback);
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

    /// Every folder a recording is filed under, for the filter offered above
    /// the table.
    fn folders(&self) -> Vec<String> {
        let mut folders = self
            .recordings
            .iter()
            .map(|r| r.folder.clone())
            .filter(|folder| !folder.is_empty())
            .collect::<Vec<_>>();

        folders.extend(self.created_folders.iter().cloned());

        folders.sort_unstable();
        folders.dedup();
        folders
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

    fn history_action(&self, action: &api::RecordingHistoryAction) -> AttrValue {
        self.l10n.text(match action {
            api::RecordingHistoryAction::Checked => "library-history-checked",
            api::RecordingHistoryAction::Repaired => "library-history-repaired",
            api::RecordingHistoryAction::Rebuilt => "library-history-rebuilt",
            api::RecordingHistoryAction::Renamed => "library-history-renamed",
            api::RecordingHistoryAction::Retired => "library-history-retired",
            api::RecordingHistoryAction::Restored => "library-history-restored",
        })
    }

    fn history_outcome(&self, outcome: &api::RecordingHistoryOutcome) -> AttrValue {
        self.l10n.text(match outcome {
            api::RecordingHistoryOutcome::Succeeded => "library-history-succeeded",
            api::RecordingHistoryOutcome::Failed => "library-history-failed",
            api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Recording) => {
                "library-history-recording"
            }
            api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Missing) => {
                "library-history-missing"
            }
            api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Removed) => {
                "library-history-removed"
            }
            api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Unreadable) => {
                "library-history-unreadable"
            }
            api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Busy) => {
                "library-history-busy"
            }
            api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Failed) => {
                "library-history-failed"
            }
        })
    }

    fn history_status(outcome: &api::RecordingHistoryOutcome) -> &'static str {
        match outcome {
            api::RecordingHistoryOutcome::Succeeded => "success",
            api::RecordingHistoryOutcome::Failed | api::RecordingHistoryOutcome::Refused(_) => {
                "danger"
            }
        }
    }

    fn history_file_outcome(&self, outcome: api::FileOutcome) -> AttrValue {
        self.l10n.text(match outcome {
            api::FileOutcome::Unchanged => "library-history-file-unchanged",
            api::FileOutcome::Rewritten => "library-history-file-rewritten",
            api::FileOutcome::Refused(_) => "library-history-file-refused",
        })
    }

    fn history_waveform_outcome(&self, outcome: api::WaveformOutcome) -> AttrValue {
        self.l10n.text(match outcome {
            api::WaveformOutcome::Unchanged => "library-history-waveform-unchanged",
            api::WaveformOutcome::Rebuilt => "library-history-waveform-rebuilt",
            api::WaveformOutcome::Refused(_) => "library-history-waveform-refused",
        })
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
                api::FileIssue::UnsupportedForRewrite => self
                    .l10n
                    .text("library-check-issue-unsupported")
                    .to_string(),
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

    /// Why a rebuild did not run, in plain words -- shown on the row's
    /// problem mark and in the log entry it wrote.
    fn rebuild_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n.text(match refusal {
            Some(api::ActionRefusal::Recording) => "library-rebuild-refused-recording",
            Some(api::ActionRefusal::Missing) => "library-rebuild-refused-missing",
            Some(api::ActionRefusal::Removed) => "library-rebuild-refused-removed",
            Some(api::ActionRefusal::Unreadable) => "library-rebuild-refused-unreadable",
            Some(api::ActionRefusal::Busy) => "library-rebuild-refused-busy",
            Some(api::ActionRefusal::Failed) | None => "library-rebuild-refused-failed",
        })
    }

    /// Why a check did not run, in plain words -- same shape as
    /// [`Self::rebuild_refusal_text`].
    fn check_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n.text(match refusal {
            Some(api::ActionRefusal::Recording) => "library-check-refused-recording",
            Some(api::ActionRefusal::Missing) => "library-check-refused-missing",
            Some(api::ActionRefusal::Removed) => "library-check-refused-removed",
            Some(api::ActionRefusal::Unreadable) => "library-check-refused-unreadable",
            Some(api::ActionRefusal::Busy) => "library-check-refused-busy",
            Some(api::ActionRefusal::Failed) | None => "library-check-refused-failed",
        })
    }

    /// Why a repair did not do part of its job, in plain words -- read from
    /// the toast a failed repair leaves.
    fn repair_refusal_text(&self, reason: api::ActionRefusal) -> AttrValue {
        self.l10n.text(match reason {
            api::ActionRefusal::Recording => "library-repair-refused-recording",
            api::ActionRefusal::Missing => "library-repair-refused-missing",
            api::ActionRefusal::Removed => "library-repair-refused-removed",
            api::ActionRefusal::Unreadable => "library-repair-refused-unreadable",
            api::ActionRefusal::Busy => "library-repair-refused-busy",
            api::ActionRefusal::Failed => "library-repair-refused-failed",
        })
    }

    /// Why a removal did not run, in plain words -- same shape as
    /// [`Self::rebuild_refusal_text`].
    fn remove_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n.text(match refusal {
            Some(api::ActionRefusal::Recording) => "library-remove-refused-recording",
            Some(api::ActionRefusal::Missing) => "library-remove-refused-missing",
            Some(api::ActionRefusal::Removed) => "library-remove-refused-removed",
            Some(api::ActionRefusal::Unreadable) => "library-remove-refused-unreadable",
            Some(api::ActionRefusal::Busy) => "library-remove-refused-busy",
            Some(api::ActionRefusal::Failed) | None => "library-remove-refused-failed",
        })
    }

    fn row(&self, ctx: &Context<Self>, recording: &api::LibraryRecording) -> Html {
        let link = ctx.link();
        let id = recording.recording_id;
        let uses = self.uses(&recording.uses);

        let playable =
            !recording.signal.is_midi() && recording_player_target(&self.global, id).is_some();
        let placeable = recording.frames > 0 && !recording.file.is_empty();
        let onname = link.callback(move |name| Msg::SetName(id, name));
        let onfolder = link.callback(move |folder| Msg::SetFolder(id, folder));

        let problem = self
            .global
            .recording_problems()
            .borrow()
            .get(&id)
            .map(|problem| problem.message.clone());

        let armed = self.confirm_repair == Some(id);
        let check = self.checks.get(&id);
        let repairing = self.repairing.contains(&id);
        let removing = self.removing.contains(&id);

        let confirm = armed.then(|| {
            html! {
                <Confirm
                    prompt={self.l10n.msg(
                        "library-repair-prompt",
                        &args([(
                            "name",
                            if recording.name.is_empty() {
                                recording.file.clone()
                            } else {
                                recording.name.clone()
                            },
                        )]),
                    )}
                    cost={self.l10n.text("library-repair-cost")}
                    action={self.l10n.text("library-repair")}
                    anchor={self.repair_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::Repair(id))}
                    oncancel={link.callback(|()| Msg::ArmRepair(None))}
                    test="library-repair-confirm"
                />
            }
        });

        let armed_remove = self.confirm_remove == Some(id);

        let remove_confirm = armed_remove.then(|| {
            let name = if recording.name.is_empty() {
                recording.file.clone()
            } else {
                recording.name.clone()
            };

            let cost = if recording.uses.is_empty() {
                self.l10n.text("library-remove-cost")
            } else {
                AttrValue::from(
                    self.l10n
                        .msg("library-remove-cost-used", &args([("uses", uses.clone())])),
                )
            };

            html! {
                <Confirm
                    prompt={self.l10n.msg("library-remove-prompt", &args([("name", name)]))}
                    {cost}
                    action={self.l10n.text("library-remove")}
                    anchor={self.remove_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::RemoveRecording(id))}
                    oncancel={link.callback(|()| Msg::ArmRemove(None))}
                    test="library-remove-confirm"
                />
            }
        });

        let oncontextmenu = link.callback(move |event: MouseEvent| {
            event.prevent_default();
            Msg::Menu(Some((
                id,
                (event.client_x() as f64, event.client_y() as f64),
            )))
        });
        let onmenukey = link.batch_callback(move |event: KeyboardEvent| {
            if event.key() == "ContextMenu" || (event.shift_key() && event.key() == "F10") {
                event.prevent_default();
                Some(Msg::Menu(Some((id, (0.0, 0.0)))))
            } else {
                None
            }
        });
        let ondragstart = Callback::from(move |event: DragEvent| {
            if let Some(data) = event.data_transfer() {
                _ = data.set_data("application/x-livemix-recording", &id.to_string());
            }
        });
        let global = self.global.clone();

        html! {
            <article class="library-card" data-test="library-row" data-recording-id={id.to_string()} tabindex="0" draggable={placeable.then_some(AttrValue::from("true"))} key={id.to_string()} {oncontextmenu} onkeydown={onmenukey} ondragstart={ondragstart}>
                <div class="library-card-heading">
                    <span class="library-card-kind">
                        <icon name={if recording.signal.is_midi() { "musical-note" } else { "speaker-wave" }} />
                        <span>{self.l10n.text("library-recording")}</span>
                    </span>
                    <span class="library-card-actions">
                        if playable {
                            <button type="button" class="btn btn-primary" data-test="library-play" title={self.l10n.text("library-play")} onclick={link.callback(move |_: MouseEvent| Msg::Play(id))}>
                                <icon name="play" />
                            </button>
                        }
                        if let Some(problem) = problem.clone() {
                            <ProblemMark message={AttrValue::from(problem)} test="library-problem" history=true onactivate={Some(link.callback(move |()| Msg::ShowHistory(id)))} />
                        }
                    </span>
                </div>
                <div class="library-card-title">
                    <TextInput
                        value={recording.name.clone()}
                        test="library-name"
                        title={self.l10n.text("library-name")}
                        placeholder={AttrValue::from(recording.file.clone())}
                        onchange={onname}
                    />
                </div>

                <span class="library-card-meta" data-test="library-detail">{self.detail(recording)}</span>

                <details class="library-recording-details" data-test="library-recording-details">
                    <summary>{self.l10n.text("library-recording-details")}</summary>
                <span class="library-card-folder">
                    <TextInput
                        value={recording.folder.clone()}
                        test="library-folder"
                        title={self.l10n.text("library-folder")}
                        placeholder={self.l10n.text("library-unfiled")}
                        onchange={onfolder}
                    />
                </span>

                <span class="library-card-usage" data-test="library-uses">
                    <span class="offscreen">{self.l10n.text("library-used-by")}</span>
                    if recording.uses.is_empty() {
                        {self.l10n.text("library-unused")}
                    } else {
                        {uses}
                    }
                </span>

                <span class="library-card-maintenance">
                    if !recording.signal.is_midi() {
                        <button type="button" class="btn" data-test="library-rebuild" title={self.l10n.text("library-rebuild")} onclick={link.callback(move |_: MouseEvent| Msg::RebuildPeaks(id))}>
                            <icon name="arrow-path" />
                        </button>
                    }
                </span>

                if let Some(check) = check {
                    <section class="library-check-result" data-test="library-check-result">
                        <span class={classes!("status-label", if check.issues.is_empty() { "success" } else { "warning" })}>
                            {self.l10n.text(if check.issues.is_empty() { "library-check-clear" } else { "library-check-found" })}
                        </span>
                        <span class="library-check-summary">{self.check_summary(recording, check)}</span>
                        if check.needs_rewrite {
                            <button ref={self.repair_anchor.clone()} type="button" class={classes!("btn", "btn-danger", repairing.then_some("disabled"))} data-test="library-repair" title={self.l10n.text("library-repair-hint")} disabled={repairing} onclick={link.callback(move |_: MouseEvent| Msg::ArmRepair(Some(id)))}>
                                <icon name="exclamation-triangle" />
                                <span>{self.l10n.text("library-repair")}</span>
                            </button>
                        } else if check.repairable {
                            <button type="button" class="btn" data-test="library-fix" title={self.l10n.text("library-fix-hint")} disabled={repairing} onclick={link.callback(move |_: MouseEvent| Msg::Repair(id))}>
                                <icon name="check" />
                                <span>{self.l10n.text("library-fix-action")}</span>
                            </button>
                        } else if !check.issues.is_empty() {
                            <span class="library-check-remedies">
                                <button type="button" class="btn" data-test="library-reveal" title={self.l10n.text("tracks-take-reveal")} onclick={link.callback(move |_: MouseEvent| { global.reveal_take(id); Msg::Menu(None) })}>
                                    <icon name="folder-open" />
                                    <span>{self.l10n.text("library-reveal-action")}</span>
                                </button>
                                <button ref={self.remove_anchor.clone()} type="button" class={classes!("btn", "btn-danger", removing.then_some("disabled"))} data-test="library-remove" title={self.l10n.text("library-remove-hint")} disabled={removing} onclick={link.callback(move |_: MouseEvent| Msg::ArmRemove(Some(id)))}>
                                    <icon name="trash" />
                                    <span>{self.l10n.text("library-remove")}</span>
                                </button>
                            </span>
                        }
                    </section>
                }

                {confirm}
                {remove_confirm}
                if let Some(entries) = self.history.get(&id) {
                    <details data-test="library-history" open={self.expanded_history.contains(&id)}>
                        <summary>{self.l10n.text("library-history")}</summary>
                        {for entries.iter().map(|entry| html! {
                            <div class="library-history-entry" data-test="library-history-entry">
                                <time class="library-history-time">{when(entry.at, self.l10n.text("retired-when-unknown"))}</time>
                                <strong class="library-history-action" data-test="library-history-action">{self.history_action(&entry.action)}</strong>
                                <span class={classes!("status-label", Self::history_status(&entry.outcome))} data-test="library-history-outcome">{self.history_outcome(&entry.outcome)}</span>
                                if let Some(detail) = &entry.detail {
                                    <span class="library-history-detail" data-test="library-history-detail">{match detail {
                                        api::RecordingHistoryDetail::Check { issues } => issues.iter().map(|issue| self.check_summary(recording, &api::CheckRecordingResponse { checked: true, refusal: None, repairable: false, needs_rewrite: false, issues: vec![issue.clone()] })).collect::<Vec<_>>().join(" "),
                                        api::RecordingHistoryDetail::Repair { file, waveform } => format!("{}; {}", self.history_file_outcome(*file), self.history_waveform_outcome(*waveform)),
                                    }}</span>
                                }
                            </div>
                        })}
                    </details>
                }
                </details>
            </article>
        }
    }

    fn card_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((id, at)) = self.menu else {
            return html! {};
        };
        let Some(recording) = self.recordings.iter().find(|r| r.recording_id == id) else {
            return html! {};
        };
        let link = ctx.link();
        let global = self.global.clone();
        let checkable = !recording.signal.is_midi();
        let playable =
            !recording.signal.is_midi() && recording_player_target(&self.global, id).is_some();
        let rebuilding = self.rebuilding_peaks.contains(&id);
        let checking = self.checking.contains(&id);
        let removing = self.removing.contains(&id);
        let check_title = if checking {
            self.l10n.text("library-check-running")
        } else {
            self.l10n.text("library-check")
        };
        let needs_rewrite = self
            .checks
            .get(&id)
            .is_some_and(|check| check.needs_rewrite)
            && !self.repairing.contains(&id);
        let needs_fix = self
            .checks
            .get(&id)
            .is_some_and(|check| check.repairable && !check.needs_rewrite)
            && !self.repairing.contains(&id);
        html! {
            <ContextMenu at={Some(at)} on_close={link.callback(|()| Msg::Menu(None))} prompt={self.l10n.text("library-menu")}>
                <menu-group>
                    if playable { <MenuItem test={Some(AttrValue::from("library-menu-play"))} label={Some(self.l10n.text("library-play"))} title={Some(self.l10n.text("library-play"))} onclick={link.callback(move |_| Msg::Play(id))}><icon name="play" />{self.l10n.text("library-play-action")}</MenuItem> }
                    if checkable {
                        <MenuItem test={Some(AttrValue::from("library-rebuild"))} disabled={rebuilding} label={Some(self.l10n.text("library-rebuild"))} title={Some(self.l10n.text(if rebuilding { "library-rebuild-running" } else { "library-rebuild" }))} onclick={link.callback(move |_| Msg::RebuildPeaks(id))}><icon name="arrow-path" />{self.l10n.text("library-rebuild-action")}</MenuItem>
                        <MenuItem test={Some(AttrValue::from("library-check"))} disabled={checking} label={Some(self.l10n.text("library-check"))} title={Some(check_title)} onclick={link.callback(move |_| Msg::Check(id))}><icon name="check" />{self.l10n.text("library-check-action")}</MenuItem>
                    }
                    <MenuItem test={Some(AttrValue::from("library-copy-path"))} label={Some(self.l10n.text("tracks-take-copy-path"))} title={Some(self.l10n.text("tracks-take-copy-path"))} onclick={link.callback({ let path = self.path(&recording.file); move |_| { crate::ui::copy(&path); Msg::Menu(None) } })}><icon name="clipboard-document" />{self.l10n.text("library-copy-path-action")}</MenuItem>
                    <MenuItem test={Some(AttrValue::from("library-reveal"))} label={Some(self.l10n.text("tracks-take-reveal"))} title={Some(self.l10n.text("tracks-take-reveal"))} onclick={link.callback(move |_| { global.reveal_take(id); Msg::Menu(None) })}><icon name="folder-open" />{self.l10n.text("library-reveal-action")}</MenuItem>
                    if needs_rewrite { <MenuItem node_ref={self.repair_anchor.clone()} danger={true} test={Some(AttrValue::from("library-repair"))} label={Some(self.l10n.text("library-repair-hint"))} title={Some(self.l10n.text("library-repair-hint"))} onclick={link.callback(move |_| Msg::ArmRepair(Some(id)))}><icon name="exclamation-triangle" />{self.l10n.text("library-repair")}</MenuItem> }
                    if needs_fix { <MenuItem test={Some(AttrValue::from("library-fix"))} label={Some(self.l10n.text("library-fix-hint"))} title={Some(self.l10n.text("library-fix-hint"))} onclick={link.callback(move |_| Msg::Repair(id))}><icon name="check" />{self.l10n.text("library-fix-action")}</MenuItem> }
                    <MenuItem node_ref={self.remove_anchor.clone()} danger={true} test={Some(AttrValue::from("library-remove"))} disabled={removing} label={Some(self.l10n.text("library-remove-hint"))} title={Some(self.l10n.text(if removing { "library-remove-running" } else { "library-remove-hint" }))} onclick={link.callback(move |_| Msg::ArmRemove(Some(id)))}><icon name="trash" />{self.l10n.text("library-remove")}</MenuItem>
                </menu-group>
            </ContextMenu>
        }
    }

    /// Render the flat logical labels as an accessible filesystem-like browser.
    /// Labels are still only one level deep; the browser must not imply disk
    /// directories or change the recording's storage location.
    fn browser_folders(
        &self,
        ctx: &Context<Self>,
        shown: &[&api::LibraryRecording],
        shown_pending: &[&PendingImport],
    ) -> Vec<Html> {
        let link = ctx.link();
        let mut folders = self.folders();
        folders.push(String::new());
        folders.sort_unstable();
        folders.dedup();

        folders
            .into_iter()
            .filter_map(|folder| {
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
                let count = recordings.len() + pending.len();
                let label = if folder.is_empty() {
                    self.l10n.text("library-unfiled")
                } else {
                    AttrValue::from(folder.clone())
                };
                let old = folder.clone();
                let remove = folder.clone();
                let selected = self.filter == folder;
                let choose = folder.clone();
                Some(html! {
                    <details class={classes!("library-folder-browser", selected.then_some("selected"))} data-test="library-folder-item" open={selected || self.filter.is_empty()}>
                        <summary data-test={if folder.is_empty() { "library-select-unfiled" } else { "library-select-folder" }} onclick={link.callback(move |_: MouseEvent| Msg::SetFilter(choose.clone()))}>
                            <span class="library-folder-label"><icon name="folder-open" /><strong>{&label}</strong></span>
                            <span class="library-folder-count">{self.l10n.msg("library-folder-count", &args([("count", count.to_string())]))}</span>
                            if !folder.is_empty() {
                                <span class="library-folder-controls" onclick={Callback::from(|event: MouseEvent| event.stop_propagation())}>
                                    <TextInput value={folder.clone()} title={self.l10n.text("library-rename-folder")} test="library-folder-name" onchange={link.callback(move |name| Msg::RenameFolder(old.clone(), name))} />
                                    <button type="button" class="btn btn-danger" data-test="library-remove-folder" title={self.l10n.text("library-remove-folder")} onclick={link.callback(move |_: MouseEvent| Msg::RemoveFolder(remove.clone()))}><icon name="trash" /></button>
                                </span>
                            }
                        </summary>
                        <div class="library-folder-recordings">
                            {for pending.into_iter().map(|pending| self.pending_row(ctx, pending))}
                            {for recordings.into_iter().map(|recording| self.row(ctx, recording))}
                            if count == 0 {
                                <span class="form-hint">{self.l10n.msg("library-folder-empty", &args([("folder", label.to_string())]))}</span>
                            }
                        </div>
                    </details>
                })
            })
            .collect()
    }

    /// Send one file to the server to become a recording in the library
    /// alone -- stored, listed, playable, organized, but placed on no lane.
    /// The current folder filter, if any, is where it lands.
    fn import(&self, ctx: &Context<Self>, token: u64, file: &web_sys::File) {
        let request = match web_sys::XmlHttpRequest::new() {
            Ok(request) => request,
            Err(error) => {
                self.errors
                    .emit(Error::new(Message::Importing, format!("{error:?}")));
                ctx.link().send_message(Msg::ImportFailed(
                    token,
                    self.l10n.text("err-import-failed"),
                ));
                return;
            }
        };

        if let Err(error) = request.open_with_async("POST", "/tracks/import", true) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed(
                token,
                self.l10n.text("err-import-failed"),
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
                None => Msg::ImportFailed(token, l10n.text("err-import-failed")),
            });

        let onload = Closure::<dyn FnMut()>::new(move || {
            let status = watching.status().unwrap_or(0);

            if !(200..300).contains(&status) {
                errors.emit(Error::bare(import_message(status)));
                fail.send_message(Msg::ImportFailed(
                    token,
                    load_l10n.text(import_message(status).key()),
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

        request.set_onload(Some(onload.as_ref().unchecked_ref()));
        onload.forget();

        if let Err(error) = request.send_with_opt_blob(Some(file)) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed(
                token,
                self.l10n.text("err-import-failed"),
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
            <article class="library-card library-import-pending" data-test="library-pending-import" data-import-token={token.to_string()}>
                <strong class="library-card-title" data-test="library-pending-name">{&pending.name}</strong>
                <span class="library-card-meta" data-test="library-pending-status">{status}</span>
                <span class="library-card-folder" data-test="library-pending-folder">
                    if pending.folder.is_empty() {
                        {self.l10n.text("library-unfiled")}
                    } else {
                        {&pending.folder}
                    }
                </span>
                if let Some(problem) = failed {
                    <span class="library-card-actions">
                        <ProblemMark message={problem} test="library-pending-problem" />
                        <button type="button" class="btn" data-test="library-import-retry" title={self.l10n.text("library-import-retry")} onclick={ctx.link().callback(move |_: MouseEvent| Msg::RetryImport(token))}>
                            <icon name="arrow-path" />
                        </button>
                        <button type="button" class="btn" data-test="library-import-dismiss" title={self.l10n.text("dismiss")} onclick={ctx.link().callback(move |_: MouseEvent| Msg::DismissImport(token))}>
                            <icon name="x-mark" />
                        </button>
                    </span>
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
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            errors,
            _errors_handle,
            recordings: Rc::new(Vec::new()),
            history: HashMap::new(),
            expanded_history: HashSet::new(),
            selected_history: None,
            filter: String::new(),
            created_folders: Vec::new(),
            new_folder: String::new(),
            creating_folder: false,
            root: NodeRef::default(),
            size: SizeWatch::new(),
            narrow: false,
            import_input: NodeRef::default(),
            next_import: 0,
            pending_imports: Vec::new(),
            import_problem: None,
            rebuilding_peaks: HashSet::new(),
            checking: HashSet::new(),
            checks: HashMap::new(),
            repairing: HashSet::new(),
            confirm_repair: None,
            repair_anchor: NodeRef::default(),
            removing: HashSet::new(),
            confirm_remove: None,
            remove_anchor: NodeRef::default(),
            menu: None,
        };

        if let Some((id, _)) = library.open_windows.history_of() {
            library.expanded_history.insert(id);
            library.selected_history = Some(id);
            library.ask_history(ctx, id);
        }
        library.ask(ctx);
        library
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Recordings(recordings) => {
                reconcile_imports(&mut self.pending_imports, &recordings);
                self.recordings = recordings;
                for recording in self.recordings.iter() {
                    self.ask_history(ctx, recording.recording_id);
                }
                true
            }
            Msg::History(id, entries) => {
                self.history.insert(id, entries);
                true
            }
            Msg::ShowHistory(id) => {
                self.open_windows.show_history(id);
                false
            }
            Msg::SetName(id, name) => {
                self.global.rename_recording(id, name.clone());
                self.edit(id, |r| r.name = name);
                true
            }
            Msg::SetFolder(id, folder) => {
                self.global.set_recording_folder(id, folder.clone());
                self.edit(id, |r| r.folder = folder);
                true
            }
            Msg::SetFilter(filter) => {
                self.filter = filter;
                true
            }
            Msg::SetNewFolder(folder) => {
                self.new_folder = folder;
                true
            }
            Msg::BeginCreateFolder => {
                self.creating_folder = true;
                true
            }
            Msg::CancelCreateFolder => {
                self.creating_folder = false;
                self.new_folder.clear();
                true
            }
            Msg::CreateFolder => {
                let folder = self.new_folder.trim().to_string();
                if folder.is_empty() || self.folders().iter().any(|existing| existing == &folder) {
                    return false;
                }
                self.created_folders.push(folder.clone());
                self.new_folder.clear();
                self.creating_folder = false;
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
                for recording in self
                    .recordings
                    .iter()
                    .filter(|recording| recording.folder == old)
                    .map(|recording| recording.recording_id)
                    .collect::<Vec<_>>()
                {
                    self.global.set_recording_folder(recording, new.clone());
                    self.edit(recording, |recording| recording.folder = new.clone());
                }
                for pending in &mut self.pending_imports {
                    if pending.folder == old {
                        pending.folder = new.clone();
                    }
                }
                if let Some(folder) = self
                    .created_folders
                    .iter_mut()
                    .find(|folder| **folder == old)
                {
                    *folder = new.clone();
                }
                if self.filter == old {
                    self.filter = new;
                }
                true
            }
            Msg::RemoveFolder(folder) => {
                let folder = folder.trim().to_string();
                if folder.is_empty() {
                    return false;
                }
                for recording in self
                    .recordings
                    .iter()
                    .filter(|recording| recording.folder == folder)
                    .map(|recording| recording.recording_id)
                    .collect::<Vec<_>>()
                {
                    self.global.set_recording_folder(recording, String::new());
                    self.edit(recording, |recording| recording.folder.clear());
                }
                for pending in &mut self.pending_imports {
                    if pending.folder == folder {
                        pending.folder.clear();
                    }
                }
                self.created_folders.retain(|existing| existing != &folder);
                if self.filter == folder {
                    self.filter.clear();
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
                    self.selected_history = Some(id);
                    self.ask_history(ctx, id);
                }
                self.open_windows = open_windows;
                true
            }
            Msg::Play(id) => {
                self.menu = None;
                self.open_windows.play_recording(id);
                false
            }
            Msg::Menu(menu) => {
                self.menu = menu;
                true
            }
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

                for index in 0..files.length() {
                    let Some(file) = files.get(index) else {
                        continue;
                    };

                    let token = self.next_import;
                    self.next_import = self.next_import.wrapping_add(1);
                    self.pending_imports.push(PendingImport {
                        token,
                        name: file.name(),
                        file: file.clone(),
                        folder: self.filter.clone(),
                        stage: ImportStage::Importing,
                    });
                    self.import(ctx, token, &file);
                }

                true
            }
            Msg::ImportSucceeded(token, id) => {
                if let Some(pending) = self
                    .pending_imports
                    .iter_mut()
                    .find(|pending| pending.token == token)
                {
                    pending.stage = ImportStage::Awaiting(id);
                    if !pending.folder.is_empty() {
                        self.global.set_recording_folder(id, pending.folder.clone());
                    }
                }
                set_import_problem(
                    &mut self.import_problem,
                    pending_import_problem(&self.pending_imports),
                );

                self.ask(ctx);
                true
            }
            Msg::ImportFailed(token, problem) => {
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
                set_import_problem(
                    &mut self.import_problem,
                    pending_import_problem(&self.pending_imports),
                );
                self.import(ctx, token, &file);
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
                self.menu = None;
                if !self.rebuilding_peaks.insert(id) {
                    return false;
                }

                let link = ctx.link().clone();
                self.global.rebuild_peaks(
                    id,
                    link.callback(move |response| Msg::PeaksRebuilt(id, response)),
                );

                true
            }
            Msg::PeaksRebuilt(id, response) => {
                self.rebuilding_peaks.remove(&id);

                if !response.rebuilt {
                    let message = self.rebuild_refusal_text(response.refusal).to_string();

                    if self.global.report_recording_problem(id, message.clone()) {
                        self.errors
                            .emit(Error::new(Message::RebuildingPeaks, message));
                    }

                    return true;
                }

                self.global.clear_recording_problem(id);
                true
            }
            Msg::Check(id) => {
                self.menu = None;
                if !self.checking.insert(id) {
                    return false;
                }

                let link = ctx.link().clone();
                self.global.check_recording(
                    id,
                    link.callback(move |response| Msg::Checked(id, response)),
                );

                true
            }
            Msg::Checked(id, response) => {
                self.checking.remove(&id);
                self.ask_history(ctx, id);

                if !response.checked {
                    let message = self.check_refusal_text(response.refusal).to_string();

                    if self.global.report_recording_problem(id, message.clone()) {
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
                self.confirm_repair = id;
                true
            }
            Msg::Repair(id) => {
                self.confirm_repair = None;

                if !self.repairing.insert(id) {
                    return false;
                }

                let link = ctx.link().clone();
                self.global.repair_recording(
                    id,
                    link.callback(move |response| Msg::Repaired(id, response)),
                );

                true
            }
            Msg::Repaired(id, response) => {
                self.repairing.remove(&id);
                self.checks.remove(&id);
                self.ask_history(ctx, id);

                let refusal = match (response.file, response.waveform) {
                    (api::FileOutcome::Refused(reason), _) => Some(reason),
                    (_, api::WaveformOutcome::Refused(reason)) => Some(reason),
                    _ => None,
                };

                if let Some(reason) = refusal {
                    let message = self.repair_refusal_text(reason).to_string();

                    if self.global.report_recording_problem(id, message.clone()) {
                        self.errors
                            .emit(Error::new(Message::RepairingRecording, message));
                    }
                } else {
                    self.global.clear_recording_problem(id);
                }

                self.ask(ctx);
                true
            }
            Msg::ArmRemove(id) => {
                self.menu = None;
                self.confirm_remove = id;
                true
            }
            Msg::RemoveRecording(id) => {
                self.confirm_remove = None;

                if !self.removing.insert(id) {
                    return false;
                }

                let link = ctx.link().clone();
                self.global.remove_recording(
                    id,
                    link.callback(move |response| Msg::Removed(id, response)),
                );

                true
            }
            Msg::Removed(id, response) => {
                self.removing.remove(&id);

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
        self.size
            .measure(&self.root, ctx.link().callback(Msg::SetWidth));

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

        let shown = self.recordings.iter().collect::<Vec<_>>();
        let shown_pending = self.pending_imports.iter().collect::<Vec<_>>();
        let importing = self
            .pending_imports
            .iter()
            .filter(|pending| matches!(pending.stage, ImportStage::Importing))
            .count();

        let onnewfolder = link.callback(Msg::SetNewFolder);

        html! {
            <column class={classes!("library-page", self.narrow.then_some("narrow"))} ref={self.root.clone()}>
                <row class="library-filter">
                    <input
                        ref={self.import_input.clone()}
                        type="file"
                        class="offscreen"
                        accept="audio/wav,audio/x-wav,.wav"
                        multiple={true}
                        data-test="library-import-file"
                        onchange={link.callback(|_: Event| Msg::Imported)}
                    />

                    <button
                        type="button"
                        class="btn"
                        data-test="library-import"
                        title={self.l10n.text("library-import")}
                        onclick={link.callback(|_: MouseEvent| Msg::Import)}
                    >
                        <icon name="arrow-up-tray" />
                        <span>{self.l10n.text("library-import-label")}</span>
                    </button>

                    if importing > 0 {
                        <span class="form-hint" data-test="library-importing">
                            {self.l10n.msg(
                                "library-importing",
                                &args([("count", importing.to_string())]),
                            )}
                        </span>
                    }
                    {self.import_problem.as_ref().map(|message| html! {
                        <ProblemMark message={message.clone()} test="library-import-problem" />
                    })}
                </row>

                <div class="library-list">
                    <div class="library-browser" data-test="library-table">
                        <section class="library-folder-create" data-test="library-folders">
                            <div>
                                <strong>{self.l10n.text("library-folders-title")}</strong>
                                <span class="form-hint">{self.l10n.text("library-folders-hint")}</span>
                            </div>
                            <button type="button" class={classes!("btn", self.filter.is_empty().then_some("active"))} data-test="library-all-folders" onclick={link.callback(|_: MouseEvent| Msg::SetFilter(String::new()))}>
                                <icon name="rectangle-stack" />
                                <span>{self.l10n.text("library-all-folders")}</span>
                            </button>
                            <span class="library-import-target" data-test="library-import-target">
                                {self.l10n.msg("library-import-target", &args([(
                                    "folder",
                                    if self.filter.is_empty() { self.l10n.text("library-all-folders").to_string() } else { self.filter.clone() },
                                )]))}
                            </span>
                            if self.creating_folder {
                                <TextInput value={self.new_folder.clone()} placeholder={self.l10n.text("library-new-folder-placeholder")} title={self.l10n.text("library-new-folder")} test="library-new-folder" onchange={onnewfolder} />
                                <button type="button" class={classes!("btn", self.new_folder.trim().is_empty().then_some("disabled"))} data-test="library-create-folder" title={self.l10n.text("library-create-folder")} disabled={self.new_folder.trim().is_empty()} onclick={link.callback(|_: MouseEvent| Msg::CreateFolder)}>
                                    <icon name="plus" />
                                    <span>{self.l10n.text("library-create-folder-label")}</span>
                                </button>
                                <button type="button" class="btn" data-test="library-cancel-folder" onclick={link.callback(|_: MouseEvent| Msg::CancelCreateFolder)}>{self.l10n.text("cancel")}</button>
                            } else {
                                <button type="button" class="btn" data-test="library-new-folder-action" title={self.l10n.text("library-new-folder")} onclick={link.callback(|_: MouseEvent| Msg::BeginCreateFolder)}>
                                    <icon name="plus" />
                                    <span>{self.l10n.text("library-new-folder")}</span>
                                </button>
                            }
                        </section>
                        if shown.is_empty() && shown_pending.is_empty() && self.folders().is_empty() {
                            <div class="entity-empty" data-test="library-none">
                                {if self.filter.is_empty() { self.l10n.text("library-none").to_string() } else { self.l10n.msg("library-folder-empty", &args([("folder", self.filter.clone())]))}}
                            </div>
                        } else {
                            {for self.browser_folders(ctx, &shown, &shown_pending)}
                        }
                    </div>
                </div>
                {self.card_menu(ctx)}
            </column>
        }
    }
}
