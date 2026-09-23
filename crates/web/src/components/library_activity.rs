//! **The Library's activity menu**: the one place that says what file work
//! is under way for the Library, and what just failed and why. It is a menu
//! in the window's bar rather than a band of the page, so a line arriving or
//! going never moves the list under the pointer, and its button says at a
//! glance whether something is running or has failed. Everything in it is read
//! from what the desk reports, so a refresh, a reload or a second client shows
//! the same: the look through the takes folder, and every operation the desk
//! runs on a recording (rebuild, check, repair, relink, remove, restore,
//! rename). An import is the one exception while its file is still on its way
//! up, which only this page knows about.
//!
//! **Adding a kind of file work** is adding a source to [`LibraryActivity`]'s
//! `entries`: work the desk runs on one recording registers with the desk's
//! recording operations under a `RecordingHistoryAction` and shows up here by
//! itself once [`operation_label`] names it; work on a folder or on the takes
//! folder as a whole reports through its own desk event, as the look does,
//! and is turned into [`Entry`]s alongside the others.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::RecordingId;
use yew::prelude::*;

use crate::Global;
use crate::components::{BarHost, RelatedItem, RelatedToolbar};
use crate::ctx::link_ctx;
use crate::l10n::{FluentValue, L10n, args};
use crate::ui::{ContextMenu, MenuItem};

/// How long an operation that failed is still said here, after it started:
/// long enough to be read on coming back to the window, short enough that
/// an old failure does not stand over the list for good. The row keeps its
/// own mark after that.
const FAILED_FOR_MS: f64 = 15.0 * 60.0 * 1000.0;

/// An import this page is sending up, which the desk knows nothing of until
/// its file arrives.
#[derive(Clone, PartialEq)]
pub(crate) struct ImportActivity {
    pub(crate) key: u64,
    pub(crate) name: String,
    /// Why it failed, once it has.
    pub(crate) failed: Option<AttrValue>,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Told when a look finishes, so the list can be read again with what it
    /// added.
    pub(crate) onfinished: Callback<()>,
    /// What each recording is called, for saying which one work is on.
    #[prop_or_default]
    pub(crate) names: Rc<HashMap<RecordingId, AttrValue>>,
    #[prop_or_default]
    pub(crate) imports: Rc<Vec<ImportActivity>>,
    /// The window's bar, where the menu's button stands.
    #[prop_or_default]
    pub(crate) host: BarHost,
}

pub(crate) enum Msg {
    Scan,
    Operations,
    SetL10n(L10n),
    Dismiss,
    DismissOperation(u64),
    Open(bool),
}

/// One line of the area: something running, with how far it has got where
/// that is known, or something that failed, with why.
pub(crate) struct Entry {
    pub(crate) test: &'static str,
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) progress: Option<f64>,
    pub(crate) failed: Option<AttrValue>,
    /// The desk operation a failed line stands for, which putting it away
    /// remembers.
    pub(crate) operation: Option<u64>,
}

/// What the desk is doing to a recording, or did, in plain words.
pub(crate) fn operation_label(
    l10n: &L10n,
    action: &api::RecordingHistoryAction,
    running: bool,
) -> AttrValue {
    if running {
        return l10n.text(match action {
            api::RecordingHistoryAction::Checked => "recording-operation-checking",
            api::RecordingHistoryAction::Repaired => "recording-operation-repairing",
            api::RecordingHistoryAction::Rebuilt => "recording-operation-rebuilding",
            api::RecordingHistoryAction::Renamed => "recording-operation-renaming",
            api::RecordingHistoryAction::Retired => "recording-operation-removing",
            api::RecordingHistoryAction::Restored => "recording-operation-restoring",
            api::RecordingHistoryAction::Relinked => "recording-operation-relinking",
        });
    }

    l10n.text(match action {
        api::RecordingHistoryAction::Checked => "library-history-checked",
        api::RecordingHistoryAction::Repaired => "library-history-repaired",
        api::RecordingHistoryAction::Rebuilt => "library-history-rebuilt",
        api::RecordingHistoryAction::Renamed => "library-history-renamed",
        api::RecordingHistoryAction::Retired => "library-history-retired",
        api::RecordingHistoryAction::Restored => "library-history-restored",
        api::RecordingHistoryAction::Relinked => "library-history-relinked",
    })
}

/// How an operation ended, in plain words.
pub(crate) fn outcome_text(l10n: &L10n, outcome: &api::RecordingHistoryOutcome) -> AttrValue {
    l10n.text(match outcome {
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
        api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Busy) => "library-history-busy",
        api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Failed) => {
            "library-history-failed"
        }
        api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Stale) => "library-history-stale",
    })
}

pub(crate) struct LibraryActivity {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    _scan: crate::state::Listener<()>,
    _operations: crate::state::Listener<()>,
    scan: api::LibraryScanEvent,
    operations: Vec<api::RecordingOperation>,
    /// Failed operations put away, by the desk's id for them.
    dismissed_operations: HashSet<u64>,
    /// The look whose result was put away, by the revision it ended on.
    dismissed: Option<u64>,
    open: bool,
    anchor: NodeRef,
}

impl Component for LibraryActivity {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        Self {
            _scan: global.on_library_scan(ctx.link().callback(|()| Msg::Scan)),
            _operations: global.on_recording_operations(ctx.link().callback(|()| Msg::Operations)),
            scan: global.library_scan(),
            operations: global.recording_operations(),
            dismissed_operations: HashSet::new(),
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            dismissed: None,
            open: false,
            anchor: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Scan => {
                let next = self.global.library_scan();
                let finished = !next.running && next.revision != self.scan.revision;
                self.scan = next;

                if finished {
                    ctx.props().onfinished.emit(());
                }

                true
            }
            Msg::Operations => {
                let next = self.global.recording_operations();
                let changed = next != self.operations;
                self.operations = next;
                changed
            }
            Msg::DismissOperation(id) => self.dismissed_operations.insert(id),
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Dismiss => {
                self.dismissed = Some(self.scan.revision);

                for id in self.failed_operations() {
                    self.dismissed_operations.insert(id);
                }

                true
            }
            Msg::Open(open) => {
                self.open = open;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let scan = self.scan_row();
        let entries = self.entries(ctx);

        let failed = entries.iter().any(|entry| entry.failed.is_some());
        let running = self.scan.running || entries.iter().any(|entry| entry.failed.is_none());
        let finished = failed || scan.as_ref().is_some_and(|(_, finished)| *finished);
        let count = entries.len() + usize::from(scan.is_some());

        let item = RelatedItem {
            test: "library-activity",
            class: classes!("library-activity-trigger"),
            icon: match (failed, running) {
                (true, _) => "exclamation-triangle",
                (false, true) => "arrow-path",
                (false, false) => "bell",
            },
            tooltip: self.l10n.text("library-activity-hint"),
            label: Some(AttrValue::from(self.l10n.msg(
                "library-activity",
                &args([("count", FluentValue::from(count))]),
            ))),
            danger: failed,
            busy: running && !failed,
            opens: true,
            node_ref: self.anchor.clone(),
            onpress: link.callback(|_: MouseEvent| Msg::Open(true)),
            ..Default::default()
        };

        let menu = self.open.then(|| {
            let rows = entries.into_iter().map(|entry| {
                let failed = entry.failed.is_some();

                let (title, onclick) = match entry.operation {
                    Some(id) => (
                        Some(self.l10n.text("library-activity-dismiss")),
                        link.callback(move |_: MouseEvent| Msg::DismissOperation(id)),
                    ),
                    None => (None, Callback::noop()),
                };

                html! {
                    <MenuItem
                        key={entry.key.clone()}
                        class="library-activity-row"
                        test={entry.test}
                        busy={!failed}
                        danger={failed}
                        {title}
                        {onclick}
                    >
                        if failed {
                            <icon name="exclamation-triangle" class="menu-glyph danger" aria-hidden="true" />
                        } else {
                            <icon name="arrow-path" class="menu-glyph library-spinner" aria-hidden="true" />
                        }
                        <div class="library-activity-text">
                            <span class="library-activity-file">{entry.label}</span>
                            if let Some(reason) = entry.failed {
                                <span class="library-activity-reason" data-test="library-activity-reason">{reason}</span>
                            }
                            if !failed {
                                <progress max="100" value={entry.progress.map(|progress| format!("{progress:.0}"))} aria-label={self.l10n.text("library-activity-progress")} />
                            }
                        </div>
                    </MenuItem>
                }
            });

            html! {
                <ContextMenu
                    icon="bell"
                    prompt={self.l10n.text("library-activity-title")}
                    anchor={self.anchor.clone()}
                    restore_focus=true
                    class="library-activity"
                    within_window=true
                    test="library-activity-menu"
                    on_close={link.callback(|()| Msg::Open(false))}
                >
                    if count == 0 {
                        <menu-note data-test="library-activity-none">{self.l10n.text("library-activity-none")}</menu-note>
                    }
                    <menu-group>
                        {for scan.map(|(row, _)| row)}
                        {for rows}
                    </menu-group>
                    if finished {
                        <separator />
                        <MenuItem
                            test="library-activity-dismiss"
                            title={self.l10n.text("library-activity-clear-hint")}
                            onclick={link.callback(|_: MouseEvent| Msg::Dismiss)}
                        >
                            <icon name="check" class="menu-glyph" aria-hidden="true" />
                            <span>{self.l10n.text("library-activity-clear")}</span>
                        </MenuItem>
                    }
                </ContextMenu>
            }
        });

        html! {
            <>
                <RelatedToolbar
                    label={self.l10n.text("library-activity-title")}
                    host={ctx.props().host.clone()}
                    items={vec![item]}
                />
                {for menu}
            </>
        }
    }
}

impl LibraryActivity {
    /// **Everything under way, and what just failed**, from each source in
    /// turn. A new kind of file work is a new source here.
    fn entries(&self, ctx: &Context<Self>) -> Vec<Entry> {
        let props = ctx.props();
        let mut entries = Vec::new();

        for import in props.imports.iter() {
            let running = import.failed.is_none();

            entries.push(Entry {
                test: "library-activity-import",
                key: format!("import-{}", import.key),
                label: self.l10n.msg(
                    if running {
                        "library-activity-importing"
                    } else {
                        "library-activity-import-failed"
                    },
                    &args([("name", FluentValue::from(import.name.clone()))]),
                ),
                progress: None,
                failed: import.failed.clone(),
                operation: None,
            });
        }

        let now = js_sys::Date::now();

        for op in &self.operations {
            let failed = match &op.outcome {
                None => None,
                Some(api::RecordingHistoryOutcome::Succeeded) => continue,
                Some(outcome) => {
                    if self.dismissed_operations.contains(&op.id)
                        || now - op.started as f64 > FAILED_FOR_MS
                    {
                        continue;
                    }

                    Some(outcome_text(&self.l10n, outcome))
                }
            };

            let name = props
                .names
                .get(&op.recording_id)
                .cloned()
                .or_else(|| op.file.clone().map(AttrValue::from))
                .unwrap_or_default();

            // A failed line names what was being done, not what would have
            // been done: "Waveform rebuilt" over a failure reads as the
            // opposite of what happened.
            let action = operation_label(&self.l10n, &op.action, true);

            let progress = op
                .progress
                .filter(|p| p.total_frames > 0 && failed.is_none())
                .map(|p| (p.frames as f64 / p.total_frames as f64 * 100.0).clamp(0.0, 100.0));

            entries.push(Entry {
                test: "library-activity-operation",
                key: format!("operation-{}", op.id),
                label: self.l10n.msg(
                    "library-activity-operation",
                    &args([
                        ("action", FluentValue::from(action.to_string())),
                        ("name", FluentValue::from(name.to_string())),
                    ]),
                ),
                progress,
                operation: failed.is_some().then_some(op.id),
                failed,
            });
        }

        entries
    }

    /// The failed operations still said here, which clearing puts away.
    fn failed_operations(&self) -> Vec<u64> {
        self.operations
            .iter()
            .filter(|op| {
                matches!(&op.outcome, Some(outcome) if *outcome != api::RecordingHistoryOutcome::Succeeded)
            })
            .map(|op| op.id)
            .collect()
    }

    /// The look through the takes folder: running, or what it found and left
    /// out, until that is put away. Answers whether it is finished, which is
    /// what clearing can put away.
    fn scan_row(&self) -> Option<(Html, bool)> {
        let scan = &self.scan;

        if scan.running {
            let line = match scan.total {
                0 => self.l10n.text("library-scan-starting").to_string(),
                total => self.l10n.msg(
                    "library-scan-running",
                    &args([
                        ("checked", FluentValue::from(scan.checked)),
                        ("total", FluentValue::from(total)),
                    ]),
                ),
            };

            return Some((
                html! {
                    <MenuItem key="scan" class="library-activity-row" test="library-scan" busy=true>
                        <icon name="arrow-path" class="menu-glyph library-spinner" aria-hidden="true" />
                        <span class="library-activity-file">{line}</span>
                    </MenuItem>
                },
                false,
            ));
        }

        let finished = scan.revision > 0
            && (scan.found > 0 || !scan.skipped.is_empty() || !scan.unmoved.is_empty());

        if !finished || self.dismissed == Some(scan.revision) {
            return None;
        }

        let found = (scan.found > 0).then(|| {
            let count = FluentValue::from(scan.found);

            html! {
                <span>{self.l10n.msg("library-scan-found", &args([("count", count)]))}</span>
            }
        });

        let skipped = (!scan.skipped.is_empty()).then(|| {
            let count = FluentValue::from(scan.skipped.len());

            html! {
                <details class="library-activity-skipped" data-test="library-scan-skipped">
                    <summary>{self.l10n.msg("library-scan-skipped", &args([("count", count)]))}</summary>
                    <ul>
                        {for scan.skipped.iter().map(|skipped| {
                            let reason = self.l10n.text(match skipped.problem {
                                api::LibraryScanProblem::Unreadable => "library-scan-unreadable",
                                api::LibraryScanProblem::NotAudio => "library-scan-not-audio",
                            });

                            html! {
                                <li data-test="library-scan-skipped-file">
                                    <span class="library-activity-file">{skipped.file.clone()}</span>
                                    <span class="library-activity-reason">{reason}</span>
                                </li>
                            }
                        })}
                    </ul>
                </details>
            }
        });

        let unmoved = (!scan.unmoved.is_empty()).then(|| {
            let count = FluentValue::from(scan.unmoved.len());

            html! {
                <details class="library-activity-skipped" data-test="library-unmoved">
                    <summary>{self.l10n.msg("library-unmoved", &args([("count", count)]))}</summary>
                    <ul>
                        {for scan.unmoved.iter().map(|unmoved| {
                            html! {
                                <li data-test="library-unmoved-file" title={unmoved.wanted.clone()}>
                                    <span class="library-activity-file">{unmoved.file.clone()}</span>
                                    <span class="library-activity-reason">
                                        {crate::components::library_names::library_refusal(&self.l10n, unmoved.refusal)}
                                    </span>
                                </li>
                            }
                        })}
                    </ul>
                </details>
            }
        });

        Some((
            html! {
                <div key="scan" class="library-activity-row library-activity-found" data-test="library-scan">
                    <icon name="magnifying-glass" class="menu-glyph" aria-hidden="true" />
                    <div class="library-activity-text">
                        {for found}
                        {for skipped}
                        {for unmoved}
                    </div>
                </div>
            },
            true,
        ))
    }
}
