//! Library file operations and compact report actions. Detailed upload
//! failures open in a scrollable modal outside the Activity menu.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::RecordingId;
use plinth::{Align, Gap, Justify, cluster, stack};
use yew::prelude::*;

use crate::Global;
use crate::components::{BarHost, RelatedItem, RelatedToolbar};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, Value, args};
use crate::ui::{ContextMenu, MenuItem, PortalHost};
use web_sys::HtmlElement;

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
    Operations,
    SetL10n(Phrases),
    Dismiss,
    DismissOperation(u64),
    Open(bool),
    Report(Report),
    CloseReport,
}

#[derive(Clone)]
pub(crate) enum Report {
    Imports(Vec<u64>),
}

impl Report {
    fn details(&self, imports: &[ImportActivity]) -> Vec<ImportActivity> {
        match self {
            Self::Imports(keys) => imports
                .iter()
                .filter(|entry| keys.contains(&entry.key) && entry.failed.is_some())
                .cloned()
                .collect(),
        }
    }
}

/// One line of the area: something running, with how far it has got where
/// that is known, or something that failed, with why.
pub(crate) struct Entry {
    pub(crate) test: &'static str,
    pub(crate) key: String,
    pub(crate) label: String,
    /// The recording the line is about, said under what is being done to it.
    pub(crate) subject: Option<AttrValue>,
    pub(crate) progress: Option<f64>,
    pub(crate) failed: Option<AttrValue>,
    /// The desk operation a failed line stands for, which putting it away
    /// remembers.
    pub(crate) operation: Option<u64>,
}

/// What the desk is doing to a recording, or did, in plain words.
pub(crate) fn operation_label(
    l10n: &Phrases,
    action: &api::RecordingHistoryAction,
    running: bool,
) -> AttrValue {
    if running {
        return l10n
            .text(match action {
                api::RecordingHistoryAction::Checked => "recording-operation-checking",
                api::RecordingHistoryAction::Repaired => "recording-operation-repairing",
                api::RecordingHistoryAction::Rebuilt => "recording-operation-rebuilding",
                api::RecordingHistoryAction::Renamed => "recording-operation-renaming",
                api::RecordingHistoryAction::Retired => "recording-operation-removing",
                api::RecordingHistoryAction::Restored => "recording-operation-restoring",
                api::RecordingHistoryAction::Relinked => "recording-operation-relinking",
                api::RecordingHistoryAction::Converted => "recording-operation-converting",
            })
            .into();
    }

    l10n.text(match action {
        api::RecordingHistoryAction::Checked => "library-history-checked",
        api::RecordingHistoryAction::Repaired => "library-history-repaired",
        api::RecordingHistoryAction::Rebuilt => "library-history-rebuilt",
        api::RecordingHistoryAction::Renamed => "library-history-renamed",
        api::RecordingHistoryAction::Retired => "library-history-retired",
        api::RecordingHistoryAction::Restored => "library-history-restored",
        api::RecordingHistoryAction::Relinked => "library-history-relinked",
        api::RecordingHistoryAction::Converted => "library-history-converted",
    })
    .into()
}

/// How an operation ended, in plain words.
pub(crate) fn outcome_text(l10n: &Phrases, outcome: &api::RecordingHistoryOutcome) -> AttrValue {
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
    .into()
}

pub(crate) struct LibraryActivity {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _operations: crate::state::Listener<()>,
    operations: Vec<api::RecordingOperation>,
    /// Failed operations put away, by the desk's id for them.
    dismissed_operations: HashSet<u64>,
    open: bool,
    anchor: NodeRef,
    report: Option<Report>,
    report_close: NodeRef,
    report_list: NodeRef,
    report_overlay: NodeRef,
    focus_report: bool,
    focus_activity: bool,
}

impl Component for LibraryActivity {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        Self {
            _operations: global.on_recording_operations(ctx.link().callback(|()| Msg::Operations)),
            operations: global.recording_operations(),
            dismissed_operations: HashSet::new(),
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open: false,
            anchor: NodeRef::default(),
            report: None,
            report_close: NodeRef::default(),
            report_list: NodeRef::default(),
            report_overlay: NodeRef::default(),
            focus_report: false,
            focus_activity: false,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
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
                for id in self.failed_operations() {
                    self.dismissed_operations.insert(id);
                }

                true
            }
            Msg::Report(report) => {
                self.report = Some(report);
                self.open = false;
                self.focus_report = true;
                true
            }
            Msg::CloseReport => {
                self.report = None;
                self.focus_activity = true;
                true
            }
            Msg::Open(open) => {
                self.open = open;
                true
            }
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, _: &Self::Properties) -> bool {
        if matches!(&self.report, Some(Report::Imports(keys)) if !ctx.props().imports.iter().any(|entry| keys.contains(&entry.key) && entry.failed.is_some()))
        {
            self.report = None;
            self.focus_activity = true;
        }
        true
    }

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        if std::mem::take(&mut self.focus_report) {
            if let Some(button) = self.report_close.cast::<HtmlElement>() {
                let _ = button.focus();
            }
        } else if std::mem::take(&mut self.focus_activity) {
            if let Some(button) = self.anchor.cast::<HtmlElement>() {
                let _ = button.focus();
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let import_keys: Vec<_> = ctx
            .props()
            .imports
            .iter()
            .filter(|entry| entry.failed.is_some())
            .map(|entry| entry.key)
            .collect();
        let import_count = import_keys.len();
        let entries = self.entries(ctx);

        let failed = import_count > 0 || entries.iter().any(|entry| entry.failed.is_some());
        let running = entries.iter().any(|entry| entry.failed.is_none());
        let finished = failed;
        let count = entries.len() + usize::from(import_count > 0);

        let item = RelatedItem {
            test: "library-activity",
            class: classes!("library-activity-trigger", failed.then_some("failing")),
            icon: match (failed, running) {
                (true, _) => "exclamation-triangle",
                (false, true) => "arrow-path",
                (false, false) => "bell",
            },
            tooltip: self.l10n.text("library-activity-hint").into(),
            label: Some(self.l10n.text("library-activity").into()),
            badge: (count > 0).then(|| AttrValue::from(count.to_string())),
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
                        <div class={classes!(stack(Gap::Snug), "fill")} data-test="library-activity-text">
                            <span class="library-activity-file">{entry.label}</span>
                            if let Some(subject) = entry.subject {
                                <span class="library-activity-subject">{subject}</span>
                            }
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
                        {for rows}
                        if import_count > 0 {
                            <MenuItem test="library-import-failures" danger=true onclick={link.callback(move |_: MouseEvent| Msg::Report(Report::Imports(import_keys.clone())))}>
                                <icon name="exclamation-triangle" class="menu-glyph" />
                                <span>{self.l10n.msg("library-import-failures", &args([("count", import_count)]))}</span>
                            </MenuItem>
                        }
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
                {self.report_view(ctx)}
            </>
        }
    }
}

impl LibraryActivity {
    fn report_view(&self, ctx: &Context<Self>) -> Html {
        let Some(report) = &self.report else {
            return Html::default();
        };
        let details = report.details(&ctx.props().imports);
        let (title, content) = match report {
            Report::Imports(_) => (
                self.l10n.text("library-import-failures-title"),
                html! { <ul class="library-failures">{for details.iter().filter_map(|entry| entry.failed.as_ref().map(|reason| html! {
                    <li class="library-failure" data-test="library-import-failed-file"><div class={stack(Gap::Snug)}><strong>{entry.name.clone()}</strong><span class="library-failure-reason">{reason.clone()}</span></div></li>
                }))}</ul> },
            ),
        };
        let close = self.report_close.clone();
        let list = self.report_list.clone();
        let onkeydown =
            ctx.link()
                .batch_callback(move |event: KeyboardEvent| match event.key().as_str() {
                    "Escape" => {
                        event.prevent_default();
                        event.stop_propagation();
                        Some(Msg::CloseReport)
                    }
                    "Tab" => {
                        event.prevent_default();
                        event.stop_propagation();
                        let at_close =
                            close
                                .get()
                                .zip(event.target())
                                .is_some_and(|(button, target)| {
                                    let button: &wasm_bindgen::JsValue = button.as_ref();
                                    let target: &wasm_bindgen::JsValue = target.as_ref();
                                    button == target
                                });
                        if let Some(next) =
                            (if at_close { &list } else { &close }).cast::<HtmlElement>()
                        {
                            let _ = next.focus();
                        }
                        None
                    }
                    _ => None,
                });
        let overlay = self.report_overlay.clone();
        let onscrim = ctx.link().batch_callback(move |event: MouseEvent| {
            overlay
                .get()
                .zip(event.target())
                .is_some_and(|(overlay, target)| {
                    let overlay: &wasm_bindgen::JsValue = overlay.as_ref();
                    let target: &wasm_bindgen::JsValue = target.as_ref();
                    overlay == target
                })
                .then_some(Msg::CloseReport)
        });
        PortalHost::body().draw(html! {
            <dialog-overlay ref={self.report_overlay.clone()} data-test="library-failure-report" onclick={onscrim}>
                <div class={classes!(stack(Gap::Tight), "dialog-panel", "projects-panel")} role="dialog" aria-modal="true" aria-label={title.clone()} {onkeydown}>
                    <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), "dialog-head")}>
                        <h2 class="fill dialog-title">{title}</h2>
                        <button ref={self.report_close.clone()} type="button" class={classes!(plinth::class::BUTTON, plinth::class::ICON)} data-test="library-failure-close" aria-label={self.l10n.text("dismiss")} onclick={ctx.link().callback(|_: MouseEvent| Msg::CloseReport)}><icon name="x-mark" /></button>
                    </div>
                    <div ref={self.report_list.clone()} class="library-failure-list" data-test="library-failure-list" tabindex="0">{content}</div>
                </div>
            </dialog-overlay>
        })
    }

    /// **Everything under way, and what just failed**, from each source in
    /// turn. A new kind of file work is a new source here.
    fn entries(&self, ctx: &Context<Self>) -> Vec<Entry> {
        let props = ctx.props();
        let mut entries = Vec::new();

        for import in props.imports.iter().filter(|entry| entry.failed.is_none()) {
            entries.push(Entry {
                test: "library-activity-import",
                key: format!("import-{}", import.key),
                label: self.l10n.msg(
                    "library-activity-importing",
                    &args([("name", Value::from(import.name.clone()))]),
                ),
                subject: None,
                progress: None,
                failed: None,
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
                label: action.to_string(),
                subject: (!name.is_empty()).then_some(name),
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
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn reports_keep_exact_sources_and_drop_retried_results() {
        let imports = vec![
            ImportActivity {
                key: 1,
                name: "first.wav".into(),
                failed: Some("Unreadable upload".into()),
            },
            ImportActivity {
                key: 2,
                name: "other.wav".into(),
                failed: Some("Other failure".into()),
            },
        ];
        let report = Report::Imports(vec![1]);
        let details = report.details(&imports);
        assert_eq!(details.len(), 1);
        assert_eq!(details[0].name, "first.wav");
        assert_eq!(details[0].failed.as_deref(), Some("Unreadable upload"));
        let mut retried = imports;
        retried[0].failed = None;
        assert!(report.details(&retried).is_empty());
    }
}
