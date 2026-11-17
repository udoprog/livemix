//! **The Library's import mode**: pick the project whose recordings to draw
//! on first (or the recordings outside any project), then one of its
//! recordings. The open project gets its own copy, which plays the same audio
//! file, so editing or removing either never reaches the other.

use std::rc::Rc;

use api::{ProjectId, RecordingId};
use sockel::{Gap, stack};
use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::Note;
use crate::components::library_names::recording_name;
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Back to the recordings.
    pub(crate) onback: Callback<()>,
    /// A copy was made, so the Library is read again.
    pub(crate) onimported: Callback<()>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Source {
    project: Option<ProjectId>,
    title: AttrValue,
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Projects(Option<api::ProjectsResponse>),
    Current(Option<api::LibraryProject>),
    Pick(Source),
    Recordings(Option<api::LibraryRecordingsResponse>),
    Import(RecordingId),
    Imported(api::ImportFromProjectResponse),
    Back,
}

pub(crate) struct LibraryImport {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    projects: Option<Vec<api::LibraryProject>>,
    open: Option<ProjectId>,
    source: Option<Source>,
    recordings: Option<Rc<Vec<api::LibraryRecording>>>,
    busy: bool,
    problem: Option<&'static str>,
}

fn refusal_key(refusal: api::ImportFromProjectRefusal) -> &'static str {
    match refusal {
        api::ImportFromProjectRefusal::NoProject => "library-import-from-no-project",
        api::ImportFromProjectRefusal::Missing => "library-import-from-missing",
        api::ImportFromProjectRefusal::Same => "library-import-from-same",
    }
}

impl Component for LibraryImport {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        global.projects(ctx.link().callback(Msg::Projects));
        global.current_project(ctx.link().callback(Msg::Current));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            projects: None,
            open: None,
            source: None,
            recordings: None,
            busy: false,
            problem: None,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Projects(response) => {
                self.projects = Some(response.map(|r| r.projects).unwrap_or_default());
                true
            }
            Msg::Current(project) => {
                self.open = project.map(|p| p.project_id);
                true
            }
            Msg::Pick(source) => {
                self.problem = None;
                self.recordings = None;
                self.global
                    .project_recordings(source.project, ctx.link().callback(Msg::Recordings));
                self.source = Some(source);
                true
            }
            Msg::Recordings(response) => {
                self.recordings = Some(Rc::new(response.map(|r| r.recordings).unwrap_or_default()));
                true
            }
            Msg::Import(recording_id) => {
                let (false, Some(source)) = (self.busy, &self.source) else {
                    return false;
                };

                self.busy = true;
                self.problem = None;
                self.global.import_from_project(
                    source.project,
                    recording_id,
                    ctx.link().callback(Msg::Imported),
                );
                true
            }
            Msg::Imported(response) => {
                self.busy = false;

                match (response.recording_id, response.refusal) {
                    (Some(_), _) => {
                        ctx.props().onimported.emit(());
                        ctx.props().onback.emit(());
                    }
                    (None, Some(refusal)) => self.problem = Some(refusal_key(refusal)),
                    (None, None) => self.problem = Some("library-import-from-failed"),
                }

                true
            }
            Msg::Back => {
                if self.source.take().is_some() {
                    self.recordings = None;
                    self.problem = None;
                    return true;
                }

                ctx.props().onback.emit(());
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let title = match &self.source {
            Some(Source { project: None, .. }) => self
                .l10n
                .text("library-import-from-unowned-title")
                .to_string(),
            Some(source) => self.l10n.msg(
                "library-import-from-recordings-title",
                &args([("name", source.title.to_string())]),
            ),
            None => self.l10n.text("library-import-from-title").to_string(),
        };

        let body = match (&self.source, &self.recordings, &self.projects) {
            (Some(_), Some(recordings), _) if recordings.is_empty() => html! {
                <p class={class::EMPTY_NOTE} data-test="library-import-from-none">{self.l10n.text("library-import-from-none")}</p>
            },
            (Some(_), Some(recordings), _) => {
                let mut ordered = recordings.iter().collect::<Vec<_>>();
                ordered.sort_by_cached_key(|r| recording_name(&self.l10n, r).to_lowercase());

                html! {
                    <div class={stack(Gap::None)} data-test="library-import-recordings">
                        {for ordered.into_iter().map(|recording| {
                            let id = recording.recording_id;
                            let name = recording_name(&self.l10n, recording);

                            html! {
                                <button key={id.to_string()} type="button" class={sockel::class::PICK_ROW} data-test="library-import-recording" data-name={name.clone()} disabled={self.busy} onclick={link.callback(move |_: MouseEvent| Msg::Import(id))}>
                                    <icon name="musical-note" class={class::ROW_GLYPH} aria-hidden="true" />
                                    <span class={sockel::class::PICK_ROW_NAME}>{name}</span>
                                    <span class={sockel::class::PICK_ROW_DETAIL}>{recording.folder.clone()}</span>
                                </button>
                            }
                        })}
                    </div>
                }
            }
            (Some(_), None, _) | (None, _, None) => html! {
                <p class={class::EMPTY_NOTE} role="status">{self.l10n.text("library-loading")}</p>
            },
            (None, _, Some(projects)) => {
                let mut others = projects
                    .iter()
                    .filter(|project| Some(project.project_id) != self.open)
                    .collect::<Vec<_>>();
                others.sort_by_cached_key(|project| project.name.to_lowercase());

                let unowned = Source {
                    project: None,
                    title: self.l10n.text("library-import-from-unowned").into(),
                };

                html! {
                    <div class={stack(Gap::None)} data-test="library-import-projects">
                        <button type="button" class={sockel::class::PICK_ROW} data-test="library-import-project-unowned" onclick={link.callback(move |_: MouseEvent| Msg::Pick(unowned.clone()))}>
                            <icon name="archive-box" class={class::ROW_GLYPH} aria-hidden="true" />
                            <span class={sockel::class::PICK_ROW_NAME}>{self.l10n.text("library-import-from-unowned")}</span>
                        </button>
                        {for others.into_iter().map(|project| {
                            let source = Source { project: Some(project.project_id), title: project.name.clone().into() };

                            html! {
                                <button key={project.project_id.to_string()} type="button" class={sockel::class::PICK_ROW} data-test="library-import-project" data-name={project.name.clone()} onclick={link.callback(move |_: MouseEvent| Msg::Pick(source.clone()))}>
                                    <icon name="folder-open" class={class::ROW_GLYPH} aria-hidden="true" />
                                    <span class={sockel::class::PICK_ROW_NAME}>{project.name.clone()}</span>
                                </button>
                            }
                        })}
                    </div>
                }
            }
        };

        html! {
            <div class={stack(Gap::Snug)} data-test="library-import-from-view">
                <div class={class::BROWSE_HEAD}>
                    <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON, sockel::class::QUIET, class::ROW_PRESS)} data-test="library-import-from-back" title={self.l10n.text("library-removed-back")} aria-label={self.l10n.text("library-removed-back")} onclick={link.callback(|_: MouseEvent| Msg::Back)}>
                        <icon name="arrow-left" />
                    </button>
                    <icon name="arrow-down-on-square" class={class::ROW_GLYPH} aria-hidden="true" />
                    <strong class={class::BROWSE_HEAD_TITLE}>{title}</strong>
                </div>
                <Note class={class::INSET} text={self.l10n.text(if self.source.is_some() { "library-import-from-recordings-hint" } else { "library-import-from-hint" })} />
                if let Some(key) = self.problem {
                    <div class={class::ERROR_CARD} role="alert" data-test="library-import-from-problem">
                        <icon name="exclamation-triangle" class={class::ERROR_CARD_ICON} aria-hidden="true" />
                        <span class={class::ERROR_CARD_TEXT}>{self.l10n.text(key)}</span>
                    </div>
                }
                {body}
            </div>
        }
    }
}
