//! **Every project the desk holds**, in a window over the page that the
//! tracks editor's Project menu opens. Projects are filed in folders the same
//! way the Library files recordings, drawn by the same pieces.
//!
//! Opening a project replaces the timeline, so it is behind a warning and
//! closes the window once the desk has done it; renaming, filing and deleting
//! leave the window open, since somebody tidying their projects is doing
//! several of those in a row.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::ProjectId;
use sockel::{Align, ClusterProps, Gap, Justify};
use wasm_bindgen::JsCast;
use web_sys::{DragEvent, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::Dialog;
use crate::components::folders::{
    EXPLORER_VERSION, ExplorerNav, ExplorerSearchChoice, ExplorerSearchContent, ExplorerState,
    Folder, FolderEditor, FolderMenu, Selection, carried, explorer_child_label, explorer_children,
    explorer_key, folder_leaf, landing, move_to_rows, nearest_folder, parent_folder, uncarried,
    valid_folder_name,
};
use crate::components::library_names::sibling_folder;
use crate::components::name_editor::NameEditor;
use crate::components::{Confirm, Sort, SortHeader, SortLead, SortTrail, when, when_short};
use crate::ctx::link_ctx;
use crate::error::{Error, ErrorSink, Message};
use crate::file_io;
use crate::l10n::{Phrases, Value, args};
use crate::state::Change;
use crate::ui::{
    ContextMenu, Landing, ProblemMark, at_item, focused_item, follow_item, is_typing, land,
    walk_rows,
};

/// The kind of drag a project row starts, carrying the project's id, which
/// is what a folder here takes.
const CARRIES: &str = "application/x-livemix-project";

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Asked to close: by the close button, by Escape, by a press on the
    /// shade around the window, or by a project having been opened.
    pub(crate) on_close: Callback<()>,
    /// Ask for a project file to import as the window opens.
    #[prop_or_default]
    pub(crate) import: bool,
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Refresh,
    Projects(Option<api::ProjectsResponse>),
    Sort(Sort),
    TracksChanged,
    /// A project's menu, at the pointer or, from the keyboard, at the row's
    /// menu button.
    Menu(Option<(ProjectId, Option<(f64, f64)>)>),
    ArmOpen(Option<ProjectId>),
    Open(ProjectId),
    Opened(ProjectId, api::ProjectResponse),
    BeginRename(Option<ProjectId>),
    SetName(String),
    CommitRename,
    Renamed(ProjectId, api::ProjectResponse),
    ArmRemove(Option<ProjectId>),
    ArmRemoveSelected,
    Remove(ProjectId),
    /// Delete everything the warning was asked about.
    RemoveMany,
    /// A press on a project, with whether it adds or takes away and whether
    /// it picks the run to it.
    Pick(ProjectId, bool, bool),
    PickAll,
    ClearPicks,
    FileMany(Vec<ProjectId>, String),
    Removed(ProjectId, api::ProjectResponse),
    Filed(ProjectId, api::ProjectResponse),
    ToggleFolder(String),
    ChooseSearch(ExplorerSearchChoice),
    SetFolderSearch(String),
    ExplorerChanged(Change<api::ConfigKey>),
    FolderMenu(Option<(String, (f64, f64))>),
    EditFolder(String),
    SetNewFolder(String),
    BeginCreateFolder,
    /// Make a folder inside the named one, which the field above that
    /// folder's own contents then names.
    BeginAddFolder(String),
    CancelCreateFolder,
    CreateFolder,
    RemoveFolder(String),
    /// The desk's answer to a folder being made, renamed or removed.
    FolderChanged(api::ProjectFolderResponse),
    Escape,
    /// Ask for a project file to import.
    ChooseImport,
    /// A file was picked, and what it held once read.
    ImportPicked,
    ImportRead(String, Option<String>),
    Imported(api::ImportProjectResponse),
}

pub(crate) struct Projects {
    _projects: crate::state::Listener<()>,
    _explorer: crate::state::Listener<Change<api::ConfigKey>>,
    _tracks: crate::state::Listener<crate::state::Change<api::TrackId>>,
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    errors: ErrorSink,
    _errors_handle: Option<ContextHandle<ErrorSink>>,
    panel: NodeRef,
    projects: Rc<Vec<api::LibraryProject>>,
    order: Sort,
    loading: bool,
    failed: bool,
    editing: Option<ProjectId>,
    name: String,
    busy: HashSet<ProjectId>,
    confirm_open: Option<ProjectId>,
    confirm_remove: Option<ProjectId>,
    selection_remove: NodeRef,
    removing_selection: bool,
    /// What the delete warning is about: the project it was asked from, or
    /// every selected one when that project is among them.
    remove_set: Vec<ProjectId>,
    selection: Selection<ProjectId>,
    /// A project just filed, whose row the hand follows to its new folder.
    follow: Option<ProjectId>,
    /// Where the hand goes once the folder just opened is drawn.
    land: Option<Landing>,
    anchors: HashMap<ProjectId, (NodeRef, NodeRef, NodeRef)>,
    menu: Option<(ProjectId, Option<(f64, f64)>)>,
    problems: HashMap<ProjectId, AttrValue>,
    recording: bool,
    folder: String,
    folder_search: String,
    folder_menu: Option<(String, (f64, f64))>,
    editing_folder: Option<String>,
    /// Every folder the desk keeps, as its last listing gave them. A folder
    /// is the desk's, so this is read and never assembled here.
    folders: Vec<String>,
    new_folder: String,
    creating_folder: bool,
    /// Which folder the name being typed is making one inside, empty for the
    /// top and `None` when a folder is being renamed instead.
    adding_in: Option<String>,
    import_input: NodeRef,
    importing: bool,
    /// Why the last project file was not imported, until another is.
    import_problem: Option<AttrValue>,
    /// A project just imported, picked out once the list holds it.
    imported: Option<ProjectId>,
}

impl Projects {
    /// Ask the desk for every project it holds. Called on open and whenever
    /// the desk says one was saved, renamed, filed or removed.
    fn ask(&mut self, ctx: &Context<Self>) {
        self.loading = true;
        self.failed = false;
        self.global.projects(ctx.link().callback(Msg::Projects));
    }

    fn explorer_state(&self) -> ExplorerState {
        ExplorerState {
            version: EXPLORER_VERSION,
            folder: self.folder.clone(),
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
            explorer_key(api::ConfigField::Project),
            value,
            api::ConfigScope::Session,
        );
    }

    fn sync_explorer(&mut self) -> bool {
        let Some(state) = self
            .global
            .session_configs()
            .borrow()
            .get(&explorer_key(api::ConfigField::Project))
            .and_then(ExplorerState::decode)
        else {
            let changed = !self.folder.is_empty()
                || !self.folder_search.is_empty()
                || !self.selection.is_empty();
            self.folder.clear();
            self.folder_search.clear();
            self.selection.clear();
            return changed;
        };
        let folder = nearest_folder(&state.folder, &self.folders);
        let selected: Vec<ProjectId> = state
            .selected
            .into_iter()
            .filter_map(|id| id.parse().ok())
            .filter(|id| {
                self.projects
                    .iter()
                    .any(|project| project.project_id == *id && project.folder == folder)
            })
            .collect();
        let changed = self.folder != folder
            || self.folder_search != state.search
            || self.selection.picked() != selected.as_slice();
        self.folder = folder;
        self.folder_search = state.search;
        self.selection.replace(selected);
        changed
    }

    /// Every project in the folder currently on screen, in row order.
    fn shown(&self) -> Vec<ProjectId> {
        self.projects
            .iter()
            .filter(|project| project.folder == self.folder)
            .map(|project| project.project_id)
            .collect()
    }

    /// What a project is called, falling back to a placeholder rather than
    /// drawing a row with no name at all.
    fn title(&self, project: &api::LibraryProject) -> String {
        if project.name.is_empty() {
            self.l10n.text("project-unnamed").to_string()
        } else {
            project.name.clone()
        }
    }

    /// **Whether any lane is still writing a take.** Read the same way the
    /// desk reads it when it refuses an open, so the control that greys and
    /// the refusal behind it agree about when opening is available.
    ///
    /// Asked once per lane change and kept, rather than asked while drawing: a
    /// take being written reports itself many times a second, and a redraw on
    /// each of those restarts the fade the greyed control is drawn with, so it
    /// never arrives anywhere.
    fn lane_is_recording(&self) -> bool {
        self.global
            .tracks()
            .borrow()
            .values()
            .any(|track| track.snippets.values().any(|snippet| snippet.recording))
    }

    /// Whether a press of Escape is for this window rather than for something
    /// standing over it: a warning, a menu, or a name being typed.
    fn escape_is_ours(&self) -> bool {
        self.confirm_open.is_none()
            && self.confirm_remove.is_none()
            && self.menu.is_none()
            && self.folder_menu.is_none()
            && self.editing.is_none()
            && !self.creating_folder
    }

    /// Put the list in the order the reader chose.
    fn reorder(&mut self) {
        let unnamed = self.l10n.text("project-unnamed").to_string();

        self.order.sort(
            Rc::make_mut(&mut self.projects).as_mut_slice(),
            |project| {
                if project.name.is_empty() {
                    unnamed.clone()
                } else {
                    project.name.clone()
                }
            },
            |project| project.saved,
            |project| u64::from(project.tracks),
        );
    }

    /// Why an open did not happen, in plain words. A reply this build cannot
    /// read at all arrives as a bare refusal with no reason on it.
    fn open_refusal_text(&self, refusal: Option<api::ProjectRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ProjectRefusal::Recording) => "project-open-refused-recording",
                Some(api::ProjectRefusal::Missing) => "project-open-refused-missing",
                Some(api::ProjectRefusal::Name) | None => "project-open-refused-failed",
            })
            .into()
    }

    /// Why a rename did not happen, in plain words.
    fn rename_refusal_text(&self, refusal: Option<api::ProjectRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ProjectRefusal::Missing) => "project-rename-refused-missing",
                Some(api::ProjectRefusal::Name) => "project-rename-refused-name",
                Some(api::ProjectRefusal::Recording) | None => "project-rename-refused-failed",
            })
            .into()
    }

    /// Why a delete did not happen, in plain words.
    fn remove_refusal_text(&self, refusal: Option<api::ProjectRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ProjectRefusal::Missing) => "project-remove-refused-missing",
                Some(api::ProjectRefusal::Recording) | Some(api::ProjectRefusal::Name) | None => {
                    "project-remove-refused-failed"
                }
            })
            .into()
    }

    /// Why a folder was not made, renamed or removed, in plain words.
    fn folder_refusal_text(&self, refusal: Option<api::ProjectFolderRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ProjectFolderRefusal::Empty) => "project-folder-refused-empty",
                Some(api::ProjectFolderRefusal::Exists) => "project-folder-refused-exists",
                Some(api::ProjectFolderRefusal::Missing) => "project-folder-refused-missing",
                Some(api::ProjectFolderRefusal::NotEmpty) => "project-folder-refused-not-empty",
                None => "project-folder-refused-failed",
            })
            .into()
    }

    /// Why a project was not moved to another folder, in plain words.
    fn file_refusal_text(&self, refusal: Option<api::ProjectRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ProjectRefusal::Missing) => "project-file-refused-missing",
                Some(api::ProjectRefusal::Recording) | Some(api::ProjectRefusal::Name) | None => {
                    "project-file-refused-failed"
                }
            })
            .into()
    }

    /// **Leave the reason on the row that was pressed, and say it once out
    /// loud.** The row keeps it until that project is acted on again, so
    /// somebody who missed the message still has somewhere to read it.
    fn report(&mut self, id: ProjectId, message: AttrValue) {
        self.errors
            .emit(Error::new(Message::UpdatingProject, message.clone()));
        self.problems.insert(id, message);
    }

    /// File one project, keeping the list on hand in step at once rather than
    /// waiting on the desk's reply to move the row.
    fn file(&mut self, ctx: &Context<Self>, id: ProjectId, folder: String) {
        if let Some(project) = Rc::make_mut(&mut self.projects)
            .iter_mut()
            .find(|p| p.project_id == id)
        {
            if project.folder == folder {
                return;
            }

            project.folder = folder.clone();
        }

        self.problems.remove(&id);
        self.global.file_project(
            id,
            folder,
            ctx.link()
                .callback(move |response| Msg::Filed(id, response)),
        );
    }

    /// **One saved project, and what can be done to it.** Opening is behind a
    /// warning because it replaces the timeline; deleting is behind one
    /// because it cannot be taken back. Filing is carrying the project's
    /// name onto a folder, the top folder / included, the same as a
    /// recording in the Library.
    ///
    /// Open greys out while any lane is writing a take, because the desk
    /// refuses the open outright then. Saying so on the control beats letting
    /// somebody agree to lose their unsaved timeline and only then be told no.
    /// The refusal stays as the backstop for the press that beats the news of
    /// a recording starting.
    fn row(&self, ctx: &Context<Self>, project: &api::LibraryProject) -> Html {
        let link = ctx.link();
        let id = project.project_id;
        let (open_anchor, remove_anchor, menu_anchor) =
            self.anchors.get(&id).cloned().unwrap_or_default();
        let busy = self.busy.contains(&id);
        let open_blocked = busy || self.recording;
        let open_label = self.l10n.text(if self.recording {
            "project-open-recording"
        } else {
            "project-open"
        });
        let name = self.title(project);
        let editing = self.editing == Some(id);
        let problem = self.problems.get(&id).cloned();

        let detail = self.l10n.msg(
            "project-summary",
            &args([
                ("tracks", Value::from(project.tracks)),
                ("takes", Value::from(project.takes)),
                (
                    "saved",
                    Value::from(when(project.saved, self.l10n.text("library-when-unknown"))),
                ),
            ]),
        );

        let open_confirm = (self.confirm_open == Some(id)).then(|| {
            html! {
                <Confirm
                    icon="arrow-up-tray"
                    prompt={self.l10n.msg("project-open-prompt", &args([("name", name.clone())]))}
                    cost={self.l10n.text("project-open-cost")}
                    action={self.l10n.text("project-open-action")}
                    anchor={open_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::Open(id))}
                    oncancel={link.callback(|()| Msg::ArmOpen(None))}
                    test="project-open-confirm"
                    restore_focus=true
                />
            }
        });

        let remove_confirm = (self.confirm_remove == Some(id)).then(|| {
            let many = self.remove_set.len();

            let (prompt, cost) = if many > 1 {
                (
                    self.l10n
                        .msg("project-remove-many-prompt", &args([("count", many)])),
                    self.l10n.text("project-remove-many-cost"),
                )
            } else {
                (
                    self.l10n
                        .msg("project-remove-prompt", &args([("name", name.clone())])),
                    self.l10n.text("project-remove-cost"),
                )
            };

            html! {
                <Confirm
                    {prompt}
                    {cost}
                    action={self.l10n.text("project-remove-action")}
                    anchor={if self.removing_selection { self.selection_remove.clone() } else { remove_anchor.clone() }}
                    onconfirm={link.callback(|()| Msg::RemoveMany)}
                    oncancel={link.callback(|()| Msg::ArmRemove(None))}
                    test="project-remove-confirm"
                    restore_focus=true
                />
            }
        });

        let carrying = carried(&self.selection.acting_on(id));
        let ondragstart = Callback::from(move |event: DragEvent| {
            if let Some(data) = event.data_transfer() {
                _ = data.set_data(CARRIES, &carrying);
                data.set_effect_allowed("move");
            }
        });

        let oncontextmenu = link.callback(move |event: MouseEvent| {
            event.prevent_default();
            Msg::Menu(Some((
                id,
                Some((event.client_x() as f64, event.client_y() as f64)),
            )))
        });

        let up = (!self.folder.is_empty()).then(|| parent_folder(&self.folder).to_owned());

        let onmenukey = link.batch_callback(move |event: KeyboardEvent| {
            let editing = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| {
                    target
                        .closest(".livemix-name-editor")
                        .ok()
                        .flatten()
                        .is_some()
                });

            if editing {
                return None;
            }

            if event.key() == "ContextMenu" || (event.shift_key() && event.key() == "F10") {
                event.prevent_default();
                return Some(Msg::Menu(Some((id, None))));
            }

            at_item(&event)?;

            let msg = match event.key().as_str() {
                "F2" if !busy => Msg::BeginRename(Some(id)),
                "Enter" if !open_blocked => Msg::ArmOpen(Some(id)),
                "Delete" if !busy => Msg::ArmRemove(Some(id)),
                "ArrowLeft" if up.is_some() => Msg::ToggleFolder(up.clone()?),
                "ArrowUp" | "ArrowDown" => {
                    walk_rows(&event);
                    event.prevent_default();

                    let to = focused_item("data-project-id")?.parse().ok()?;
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
            Some(msg)
        });

        let ondblclick = link.batch_callback(move |event: MouseEvent| {
            let on_control = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| target.closest("button, form").ok().flatten().is_some());

            (!on_control && !open_blocked).then_some(Msg::ArmOpen(Some(id)))
        });

        let onclick = link.batch_callback(move |event: MouseEvent| {
            let on_control = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| target.closest("button, form").ok().flatten().is_some());

            (!on_control)
                .then(|| Msg::Pick(id, event.ctrl_key() || event.meta_key(), event.shift_key()))
        });

        let selected = self.selection.contains(id);
        let batch = self.selection.acting_on(id).len() > 1;

        html! {
            <article ref={menu_anchor.clone()} class={classes!(class::PROJECT_ROW, selected.then_some(class::SELECTED))} data-test="project" data-project-id={id.to_string()} key={id.to_string()} tabindex="0" data-row="" aria-selected={selected.to_string()} {onclick} {oncontextmenu} {ondblclick} onkeydown={onmenukey}>
                <div class={class::BROWSE_HEAD}>
                    if self.selection.picked().len() > 1 {
                        {self.selection.mark(id)}
                    } else {
                        <icon name="rectangle-stack" class={class::PROJECT_GLYPH} aria-hidden="true" />
                    }
                    if editing {
                        <NameEditor
                            test="project-editor"
                            field="project-rename-field"
                            save="project-rename-save"
                            cancel="project-rename-cancel"
                            label={self.l10n.text("project-name")}
                            save_label={self.l10n.text("project-rename-save")}
                            value={self.name.clone()}
                            valid={!self.name.trim().is_empty()}
                            oninput={link.callback(Msg::SetName)}
                            onsubmit={link.callback(|()| Msg::CommitRename)}
                            oncancel={link.callback(|()| Msg::BeginRename(None))}
                        />
                    } else {
                        <div ref={remove_anchor.clone()} class={classes!(ClusterProps { gap: Gap::Medium, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::FILL, class::PROJECT_TEXT)} draggable={(!busy).to_string()} title={self.l10n.text(if batch { "projects-selection-drag-hint" } else { "projects-drag-hint" })} {ondragstart}>
                            <span class={class::PROJECT_NAME} data-test="project-name">{name.clone()}</span>
                        </div>
                        if let Some(problem) = problem {
                            <ProblemMark message={problem} test="project-problem" />
                        }
                        <span class={classes!(class::SORT_CELL, class::SORT_CELL_MODIFIED)} data-test="project-modified" title={when(project.saved, self.l10n.text("library-when-unknown"))}>{when_short(project.saved, &self.l10n)}</span>
                        <span class={classes!(class::SORT_CELL, class::SORT_CELL_SIZE)} data-test="project-lanes" title={detail}>{project.tracks}</span>
                        <sockel::Button node_ref={open_anchor.clone()} class={classes!(class::ROW_PRESS, class::REVEAL, open_blocked.then_some(class::DISABLED))} variant={sockel::ButtonVariant::Quiet} icon={busy_icon("arrow-up-tray", busy)} disabled={open_blocked} testid="project-open" title={open_label.clone()} label={open_label.clone()} onclick={link.callback(move |_: MouseEvent| Msg::ArmOpen(Some(id)))} />
                    }
                </div>
                {open_confirm}
                {remove_confirm}
            </article>
        }
    }

    /// **What can be done to one project**, the way a file manager offers it
    /// on a right-click: open it, rename it where its name is shown, or
    /// delete it behind the same warning the row's own button gives.
    fn project_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((id, at)) = self.menu else {
            return Html::default();
        };

        let Some(project) = self.projects.iter().find(|p| p.project_id == id) else {
            return Html::default();
        };

        let link = ctx.link();
        let busy = self.busy.contains(&id);
        let open_blocked = busy || self.recording;
        let (_, _, menu_anchor) = self.anchors.get(&id).cloned().unwrap_or_default();
        let acting = self.selection.acting_on(id);

        let prompt = if acting.len() > 1 {
            AttrValue::from(
                self.l10n
                    .msg("selection-count", &args([("count", acting.len())])),
            )
        } else {
            AttrValue::from(self.title(project))
        };

        html! {
            <ContextMenu icon="rectangle-stack" restore_focus=true {at} anchor={menu_anchor} prompt={prompt} on_close={link.callback(|()| Msg::Menu(None))}>
                <menu-group>
                    <sockel::MenuItem
                        testid="project-menu-open"
                        disabled={open_blocked}
                        title={self.l10n.text(if self.recording { "project-open-recording" } else { "project-open" })}
                        onclick={link.batch_callback(move |_| vec![Msg::Menu(None), Msg::ArmOpen(Some(id))])}
                        icon={html! { <icon name="arrow-up-tray" class={class::MENU_GLYPH} aria-hidden="true" /> }}
                    >
                        {self.l10n.text("project-open")}
                    </sockel::MenuItem>
                    <sockel::MenuItem
                        testid="project-menu-rename"
                        disabled={busy}
                        onclick={link.batch_callback(move |_| vec![Msg::Menu(None), Msg::BeginRename(Some(id))])}
                        icon={html! { <icon name="pencil-square" class={class::MENU_GLYPH} aria-hidden="true" /> }}
                    >
                        {self.l10n.text("project-menu-rename")}
                    </sockel::MenuItem>
                </menu-group>

                {move_to_rows(
                    &self.l10n,
                    "project-move-to",
                    &project.folder,
                    &self.folders,
                    self.l10n.text("projects-unfiled").into(),
                    link.batch_callback(move |folder| {
                        vec![Msg::Menu(None), Msg::FileMany(acting.clone(), folder)]
                    }),
                )}

                <separator />

                <menu-group>
                    <sockel::MenuItem
                        testid="project-menu-remove"
                        danger=true
                        disabled={busy}
                        onclick={link.batch_callback(move |_| vec![Msg::Menu(None), Msg::ArmRemove(Some(id))])}
                        icon={html! { <icon name="trash" class={classes!(class::MENU_GLYPH, class::DANGER)} aria-hidden="true" /> }}
                    >
                        {self.l10n.text("project-remove-action")}
                    </sockel::MenuItem>
                </menu-group>
            </ContextMenu>
        }
    }

    /// Every folder with its projects in it, the unfiled one first and each
    /// top folder after it.
    fn folders_view(&self, ctx: &Context<Self>) -> Html {
        self.folder_html(ctx, &self.folder)
    }

    /// **One folder, the folders kept inside it, and the projects filed in
    /// it.** A folder kept inside another is drawn inside it, which is what
    /// makes the list indented, and its heading carries the last part of its
    /// name alone: the parts before that name the folders it is already
    /// drawn inside. The stored name is still the whole path, which is what
    /// the desk files projects under and reads its nesting from.
    ///
    /// The unfiled folder, /, stands beside the top folders rather than
    /// around them, and a folder made inside it is a top folder.
    fn folder_html(&self, ctx: &Context<Self>, folder: &str) -> Html {
        let link = ctx.link();
        let folder = folder.to_owned();

        let projects = self
            .projects
            .iter()
            .filter(|p| p.folder == folder)
            .collect::<Vec<_>>();

        let inside = explorer_children(&folder, &self.folders)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();

        let label = if folder.is_empty() {
            self.l10n.text("projects-unfiled").into()
        } else {
            AttrValue::from(folder_leaf(&folder).to_owned())
        };

        let adding = (self.creating_folder
            && self.editing_folder.is_none()
            && self.adding_in.as_deref() == Some(folder.as_str()))
        .then(|| self.folder_editor(ctx));

        let toggle = folder.clone();
        let menu = folder.clone();
        let file = folder.clone();
        let add = folder.clone();

        html! {
            <Folder
                key={folder.clone()}
                bare=true
                test="projects"
                folder={folder.clone()}
                {label}
                count={projects.len()}
                expanded=true
                selected=false
                ontoggle={link.callback(move |()| Msg::ToggleFolder(toggle.clone()))}
                onparent={link.callback({ let parent = parent_folder(&folder).to_owned(); move |()| Msg::ToggleFolder(parent.clone()) })}
                onmenu={link.callback(move |at| Msg::FolderMenu(Some((menu.clone(), at))))}
                onadd={Some(link.callback(move |()| Msg::BeginAddFolder(add.clone())))}
                renaming={(self.editing_folder.as_deref() == Some(folder.as_str())).then(|| self.folder_editor(ctx))}
                carries={CARRIES}
                onfile={link.callback(move |carried: String| {
                    Msg::FileMany(uncarried(&carried), file.clone())
                })}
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
                            test="projects"
                            folder={child.clone()}
                            {label}
                            count={self.projects.iter().filter(|item| item.folder == child).count()}
                            expanded={adding}
                            selected={false}
                            busy={false}
                            ontoggle={link.callback(move |()| Msg::ToggleFolder(open.clone()))}
                            onparent={link.callback({ let parent = parent_folder(&folder).to_owned(); move |()| Msg::ToggleFolder(parent.clone()) })}
                            onmenu={link.callback(move |at| Msg::FolderMenu(Some((menu.clone(), at))))}
                            onadd={Some(link.callback(move |()| Msg::BeginAddFolder(add.clone())))}
                            renaming={(self.editing_folder.as_deref() == Some(child.as_str())).then(|| self.folder_editor(ctx))}
                            carries={CARRIES}
                            onfile={link.callback(move |carried: String| Msg::FileMany(uncarried(&carried), file.clone()))}
                        >{for adding.then(|| self.folder_editor(ctx))}</Folder>
                    }
                })}
                {for projects.into_iter().map(|project| self.row(ctx, project))}
            </Folder>
        }
    }

    /// Whether no project is filed in `folder` and no folder is kept inside
    /// it, which is what the desk asks before it lets one go. Asked here too,
    /// so the menu greys its own entry rather than offering a press that is
    /// always refused.
    fn folder_is_empty(&self, folder: &str) -> bool {
        let inside = format!("{folder}/");
        let holds = |filed: &str| filed == folder || filed.starts_with(&inside);

        !self.projects.iter().any(|p| holds(&p.folder))
            && !self.folders.iter().any(|kept| kept.starts_with(&inside))
    }

    fn folder_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((folder, at)) = &self.folder_menu else {
            return Html::default();
        };

        let rename = folder.clone();
        let remove = folder.clone();

        html! {
            <FolderMenu
                test="projects"
                folder={folder.clone()}
                at={*at}
                empty={self.folder_is_empty(folder)}
                onrename={ctx.link().callback(move |()| Msg::EditFolder(rename.clone()))}
                onremove={ctx.link().callback(move |()| Msg::RemoveFolder(remove.clone()))}
                onclose={ctx.link().callback(|()| Msg::FolderMenu(None))}
            />
        }
    }

    /// **Where the name being typed puts the folder.** The field holds one
    /// name, never a path, so what the desk is told is that name under the
    /// folder it is being made in -- or beside the folder being renamed,
    /// which is what keeps a rename from lifting a folder to the top.
    fn new_folder_path(&self, name: &str) -> String {
        match (self.editing_folder.as_deref(), self.adding_in.as_deref()) {
            (Some(old), _) => sibling_folder(old, name),
            (None, Some(parent)) if !parent.is_empty() => format!("{parent}/{name}"),
            _ => name.to_owned(),
        }
    }

    fn folder_editor(&self, ctx: &Context<Self>) -> Html {
        let folder = self.new_folder_path(self.new_folder.trim());
        let valid = valid_folder_name(&folder, self.editing_folder.as_deref(), &self.folders);

        html! {
            <FolderEditor
                test="projects"
                renaming={self.editing_folder.is_some()}
                value={self.new_folder.clone()}
                {valid}
                oninput={ctx.link().callback(Msg::SetNewFolder)}
                onsubmit={ctx.link().callback(|()| Msg::CreateFolder)}
                oncancel={ctx.link().callback(|()| Msg::CancelCreateFolder)}
            />
        }
    }
}

impl Projects {
    /// Open the browser's file picker on the hidden input, cleared first so
    /// picking the same file twice still counts as a pick.
    fn choose_import(&self) {
        let Some(input) = self.import_input.cast::<HtmlInputElement>() else {
            return;
        };

        input.set_value("");
        input.click();
    }

    fn import_picked(&mut self, ctx: &Context<Self>) {
        let Some(file) = self
            .import_input
            .cast::<HtmlInputElement>()
            .and_then(|input| input.files())
            .and_then(|files| files.get(0))
        else {
            return;
        };

        self.importing = true;
        let name = file_io::file_stem(&file.name()).to_owned();
        file_io::read_text(
            &file,
            ctx.link()
                .callback(move |json| Msg::ImportRead(name.clone(), json)),
        );
    }

    fn import_read(&mut self, ctx: &Context<Self>, name: String, json: Option<String>) {
        let Some(json) = json else {
            self.importing = false;
            self.import_problem = Some(self.l10n.text("projects-import-refused-malformed").into());
            return;
        };

        self.global
            .import_project(name, json, ctx.link().callback(Msg::Imported));
    }

    /// **What came of an import.** A refusal stands as one line over the
    /// list until the next import; a new project is picked out once the
    /// desk's next listing holds it.
    fn imported_project(&mut self, response: api::ImportProjectResponse) {
        self.importing = false;

        if response.project_id.is_empty() {
            self.import_problem = Some(
                self.l10n
                    .text(match response.refusal {
                        Some(api::ProjectImportRefusal::Malformed) => {
                            "projects-import-refused-malformed"
                        }
                        Some(api::ProjectImportRefusal::Newer) => "projects-import-refused-newer",
                        None => "projects-import-refused-failed",
                    })
                    .into(),
            );
            return;
        }

        self.import_problem = None;
        self.imported = Some(response.project_id);
        self.pick_imported();
    }

    /// Show and select the project just imported, if the list holds it yet.
    fn pick_imported(&mut self) {
        let Some(id) = self.imported else {
            return;
        };

        let Some(project) = self.projects.iter().find(|p| p.project_id == id) else {
            return;
        };

        self.imported = None;
        self.folder = project.folder.clone();
        self.selection.only(id);
        self.follow = Some(id);
        self.publish_explorer();
    }

    /// The one line saying why the last file was not imported, with the
    /// press that picks another.
    fn import_problem_card(&self, ctx: &Context<Self>) -> Html {
        let Some(problem) = self.import_problem.clone() else {
            return Html::default();
        };

        html! {
            <div class={classes!(class::ERROR_CARD, class::PROJECTS_IMPORT_PROBLEM)} role="alert" data-test="projects-import-problem">
                <icon name="exclamation-triangle" class={class::ERROR_CARD_ICON} aria-hidden="true" />
                <span class={class::ERROR_CARD_TEXT} title={problem.clone()}>{problem}</span>
                <sockel::Button
                    class={class::ERROR_CARD_ACTION}
                    testid="projects-import-again"
                    onclick={ctx.link().callback(|_: MouseEvent| Msg::ChooseImport)}
                >
                    {self.l10n.text("projects-import-again")}
                </sockel::Button>
            </div>
        }
    }
}

fn busy_icon(name: &'static str, busy: bool) -> Html {
    html! { <icon name={if busy { "arrow-path" } else { name }} class={classes!(busy.then_some(class::LIBRARY_SPINNER))} aria-hidden="true" /> }
}

impl Component for Projects {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));
        let (errors, _errors_handle) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        let mut projects = Self {
            _projects: global.on_projects(ctx.link().callback(|()| Msg::Refresh)),
            _explorer: global.on_config(ctx.link().callback(Msg::ExplorerChanged)),
            _tracks: global.on_tracks(ctx.link().callback(|_| Msg::TracksChanged)),
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            panel: NodeRef::default(),
            projects: Rc::new(Vec::new()),
            order: Sort::load("projects"),
            loading: false,
            failed: false,
            editing: None,
            name: String::new(),
            busy: HashSet::new(),
            confirm_open: None,
            confirm_remove: None,
            selection_remove: NodeRef::default(),
            removing_selection: false,
            remove_set: Vec::new(),
            selection: Selection::default(),
            follow: None,
            land: None,
            anchors: HashMap::new(),
            problems: HashMap::new(),
            recording: false,
            folder: String::new(),
            folder_search: String::new(),
            folder_menu: None,
            editing_folder: None,
            folders: Vec::new(),
            new_folder: String::new(),
            creating_folder: false,
            adding_in: None,
            menu: None,
            import_input: NodeRef::default(),
            importing: false,
            import_problem: None,
            imported: None,
        };

        projects.recording = projects.lane_is_recording();
        projects.ask(ctx);
        projects
    }

    /// **Nothing the editor hands down is worth a redraw.** The one prop is a
    /// close callback that is new on every editor render and always reaches
    /// the same message, and a redraw from outside puts the names this window
    /// holds back over what is in its fields.
    fn changed(&mut self, _: &Context<Self>, _: &Self::Properties) -> bool {
        false
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Refresh => {
                self.ask(ctx);
                true
            }
            Msg::Projects(response) => {
                self.loading = false;

                match response {
                    Some(response) => {
                        self.anchors
                            .retain(|id, _| response.projects.iter().any(|p| p.project_id == *id));
                        self.problems
                            .retain(|id, _| response.projects.iter().any(|p| p.project_id == *id));

                        for project in &response.projects {
                            self.anchors.entry(project.project_id).or_default();
                        }

                        self.folders = response.folders;
                        self.folder = nearest_folder(&self.folder, &self.folders);
                        self.selection
                            .retain(|id| response.projects.iter().any(|p| p.project_id == id));
                        self.projects = Rc::new(response.projects);
                        self.reorder();
                        self.sync_explorer();
                        self.pick_imported();
                        self.failed = false;
                    }
                    None => self.failed = true,
                }

                true
            }
            Msg::TracksChanged => {
                let recording = self.lane_is_recording();
                let changed = self.recording != recording;
                self.recording = recording;
                changed
            }
            Msg::Menu(menu) => {
                self.menu = menu;
                true
            }
            Msg::ArmOpen(id) => {
                self.confirm_open = id;
                true
            }
            Msg::Open(id) => {
                self.confirm_open = None;
                self.busy.insert(id);
                self.problems.remove(&id);
                self.global.open_project(
                    id,
                    ctx.link()
                        .callback(move |response| Msg::Opened(id, response)),
                );
                true
            }
            Msg::Opened(id, response) => {
                self.busy.remove(&id);

                if !response.ok {
                    let message = self.open_refusal_text(response.refusal);
                    self.report(id, message);
                    return true;
                }

                ctx.props().on_close.emit(());
                false
            }
            Msg::BeginRename(id) => {
                self.name = id
                    .and_then(|id| self.projects.iter().find(|p| p.project_id == id))
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                self.editing = id;
                true
            }
            Msg::SetName(name) => {
                self.name = name;
                true
            }
            Msg::CommitRename => {
                let Some(id) = self.editing.take() else {
                    return false;
                };

                let name = self.name.trim().to_owned();

                if name.is_empty() {
                    return true;
                }

                self.busy.insert(id);
                self.problems.remove(&id);
                self.global.rename_project(
                    id,
                    name,
                    ctx.link()
                        .callback(move |response| Msg::Renamed(id, response)),
                );
                true
            }
            Msg::Renamed(id, response) => {
                self.busy.remove(&id);

                if !response.ok {
                    let message = self.rename_refusal_text(response.refusal);
                    self.report(id, message);
                    return true;
                }

                self.ask(ctx);
                true
            }
            Msg::ArmRemoveSelected => {
                self.remove_set = self.selection.picked().to_vec();
                self.confirm_remove = self.remove_set.first().copied();
                self.removing_selection = true;
                true
            }
            Msg::ArmRemove(id) => {
                self.removing_selection = false;
                self.remove_set = id
                    .map(|id| self.selection.acting_on(id))
                    .unwrap_or_default();
                self.confirm_remove = id;
                true
            }
            Msg::Remove(id) => {
                self.confirm_remove = None;
                self.busy.insert(id);
                self.problems.remove(&id);
                self.global.remove_project(
                    id,
                    ctx.link()
                        .callback(move |response| Msg::Removed(id, response)),
                );
                true
            }
            Msg::Removed(id, response) => {
                self.busy.remove(&id);

                if !response.ok {
                    let message = self.remove_refusal_text(response.refusal);
                    self.report(id, message);
                    return true;
                }

                self.ask(ctx);
                true
            }
            Msg::RemoveMany => {
                let ids = std::mem::take(&mut self.remove_set);
                ctx.link()
                    .send_message_batch(ids.into_iter().map(Msg::Remove).collect());
                self.confirm_remove = None;
                true
            }
            Msg::Pick(id, toggle, extend) => {
                let shown = self.shown();
                self.selection.press(id, toggle, extend, &shown);
                self.publish_explorer();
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
                self.publish_explorer();
                true
            }
            Msg::FileMany(ids, folder) => {
                self.follow = ids.first().copied();

                for id in ids {
                    self.file(ctx, id, folder.clone());
                }

                true
            }
            Msg::Filed(id, response) => {
                if !response.ok {
                    let message = self.file_refusal_text(response.refusal);
                    self.report(id, message);
                }

                self.ask(ctx);
                true
            }
            Msg::ToggleFolder(folder) => {
                let folder = nearest_folder(&folder, &self.folders);
                if self.folder != folder {
                    self.selection.clear();
                }
                self.land = landing(&self.folder, &folder).or(self.land.take());
                self.folder = folder;
                self.publish_explorer();
                true
            }
            Msg::ChooseSearch(choice) => {
                match choice {
                    ExplorerSearchChoice::Folder(folder) => {
                        let folder = nearest_folder(&folder, &self.folders);
                        if self.folder != folder {
                            self.selection.clear();
                        }
                        self.folder = folder;
                        self.publish_explorer();
                    }
                    ExplorerSearchChoice::Content(id) => {
                        let Ok(id) = id.parse::<ProjectId>() else {
                            return false;
                        };
                        let Some(project) = self
                            .projects
                            .iter()
                            .find(|project| project.project_id == id)
                        else {
                            return false;
                        };
                        self.folder = project.folder.clone();
                        self.selection.only(id);
                        self.follow = Some(id);
                        self.publish_explorer();
                    }
                }
                true
            }
            Msg::SetFolderSearch(search) => {
                self.folder_search = search;
                self.publish_explorer();
                true
            }
            Msg::ExplorerChanged(change) => match change {
                Change::All => self.sync_explorer(),
                Change::One(key) if key == explorer_key(api::ConfigField::Project) => {
                    self.sync_explorer()
                }
                Change::One(_) => false,
            },
            Msg::FolderMenu(menu) => {
                self.folder_menu = menu;
                true
            }
            Msg::EditFolder(folder) => {
                self.folder_menu = None;
                self.new_folder = folder_leaf(&folder).to_owned();
                self.editing_folder = Some(folder);
                self.adding_in = None;
                self.creating_folder = true;
                true
            }
            Msg::SetNewFolder(folder) => {
                self.new_folder = folder;
                true
            }
            Msg::BeginCreateFolder => {
                self.new_folder.clear();
                self.editing_folder = None;
                self.adding_in = Some(self.folder.clone());
                self.creating_folder = true;
                true
            }
            Msg::BeginAddFolder(parent) => {
                self.new_folder.clear();
                self.editing_folder = None;
                self.adding_in = Some(parent);
                self.creating_folder = true;
                true
            }
            Msg::CancelCreateFolder => {
                self.creating_folder = false;
                self.editing_folder = None;
                self.adding_in = None;
                self.new_folder.clear();
                true
            }
            Msg::CreateFolder => {
                let folder = self.new_folder_path(self.new_folder.trim());

                if !valid_folder_name(&folder, self.editing_folder.as_deref(), &self.folders) {
                    return false;
                }

                let done = ctx.link().callback(Msg::FolderChanged);

                match self.editing_folder.take() {
                    Some(old) => {
                        self.global.rename_project_folder(old, folder, done);
                    }
                    None => {
                        self.global.create_project_folder(folder, done);
                    }
                }

                self.new_folder.clear();
                self.creating_folder = false;
                self.adding_in = None;
                true
            }
            Msg::RemoveFolder(folder) => {
                self.folder_menu = None;

                if !self.folder_is_empty(&folder) {
                    return true;
                }

                if self.folder == folder {
                    self.folder = parent_folder(&folder).to_owned();
                    self.publish_explorer();
                }

                self.global
                    .remove_project_folder(folder, ctx.link().callback(Msg::FolderChanged));

                true
            }
            Msg::FolderChanged(response) => {
                if !response.ok {
                    let message = self.folder_refusal_text(response.refusal);
                    self.errors
                        .emit(Error::new(Message::UpdatingProject, message));
                }

                self.ask(ctx);
                true
            }
            Msg::ChooseImport => {
                self.choose_import();
                false
            }
            Msg::ImportPicked => {
                self.import_picked(ctx);
                true
            }
            Msg::ImportRead(name, json) => {
                self.import_read(ctx, name, json);
                true
            }
            Msg::Imported(response) => {
                self.imported_project(response);
                true
            }
            Msg::Sort(order) => {
                self.order = order;
                order.store("projects");
                self.reorder();
                true
            }
            Msg::Escape => {
                if self.escape_is_ours() {
                    ctx.props().on_close.emit(());
                }

                false
            }
        }
    }

    /// Put the hand in the window as it opens, so Escape reaches it, and ask
    /// for the file to import when that is what it was opened for.
    fn rendered(&mut self, ctx: &Context<Self>, first: bool) {
        let Some(panel) = self.panel.cast::<HtmlElement>() else {
            return;
        };

        if first {
            _ = panel.focus();

            if ctx.props().import {
                self.choose_import();
            }
        }

        if let Some(id) = self.follow.take() {
            follow_item(&panel, &format!("[data-project-id='{id}']"));
        }

        if let Some(landing) = self.land.take() {
            land(
                &panel,
                ".livemix-projects-list",
                "[data-test='projects-parent']",
                &landing,
            );
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let selection_busy = self
            .selection
            .picked()
            .iter()
            .any(|id| self.busy.contains(id));

        let up = (!self.folder.is_empty()).then(|| parent_folder(&self.folder).to_owned());

        let panel = self.panel.clone();

        let onkeydown =
            link.batch_callback(move |event: KeyboardEvent| match event.key().as_str() {
                "Escape" => Some(Msg::Escape),
                "ArrowLeft"
                    if event
                        .target()
                        .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
                        == panel.get() =>
                {
                    event.prevent_default();
                    Some(Msg::ToggleFolder(up.clone()?))
                }
                _ => None,
            });

        let escape_clears = !self.selection.is_empty()
            && self.menu.is_none()
            && self.confirm_open.is_none()
            && self.confirm_remove.is_none();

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

        html! {
            <>
            <Dialog
                test="projects"
                icon="folder-open"
                title={self.l10n.text("projects-title")}
                class={class::PROJECTS_PANEL}
                panel={self.panel.clone()}
                onkeydown={onkeydown}
                actions={html! {
                    <>
                    <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON, self.importing.then_some(class::DISABLED))} data-test="projects-import" disabled={self.importing} aria-busy={self.importing.to_string()} title={self.l10n.text("projects-import-hint")} aria-label={self.l10n.text("projects-import")} onclick={link.callback(|_: MouseEvent| Msg::ChooseImport)}>
                        {busy_icon("document-arrow-up", self.importing)}
                    </button>
                    <sockel::Button icon={html! { <icon name="folder-plus" /> }} testid="projects-new-folder-action" title={self.l10n.text("projects-new-folder-hint")} label={self.l10n.text("projects-new-folder")} onclick={link.callback(|_: MouseEvent| Msg::BeginCreateFolder)} />
                    </>
                }}
                on_close={ctx.props().on_close.clone()}
            >
                    <input ref={self.import_input.clone()} type="file" class={class::OFFSCREEN} accept=".json,application/json" data-test="projects-import-file" onchange={link.callback(|_: Event| Msg::ImportPicked)} />
                    {self.import_problem_card(ctx)}
                    <ExplorerNav test="projects" carries={CARRIES} onfile={link.callback(|(carried, folder): (String, String)| Msg::FileMany(uncarried(&carried), folder))} folder={self.folder.clone()} search={self.folder_search.clone()} folders={self.folders.clone()} contents={self.projects.iter().map(|project| ExplorerSearchContent { id: project.project_id.to_string(), name: self.title(project), search: self.title(project), folder: project.folder.clone() }).collect::<Vec<_>>()} onopen={link.callback(Msg::ToggleFolder)} onchoose={link.callback(Msg::ChooseSearch)} onsearch={link.callback(Msg::SetFolderSearch)} />
                    <div class={class::PROJECTS_LIST} data-test="projects-list" data-rows="" onkeydown={onlistkey.clone()}>
                        if !self.failed && !self.projects.is_empty() {
                            <SortHeader
                                test="projects"
                                lead={SortLead::Glyph}
                                trail={SortTrail::Press}
                                sort={self.order}
                                modified={self.l10n.text("projects-column-modified")}
                                size={self.l10n.text("projects-column-lanes")}
                                onsort={link.callback(Msg::Sort)}
                            />
                        }
                        if self.failed {
                            <p class={class::FOLDER_EMPTY} role="alert" data-test="projects-failed">{self.l10n.text("projects-load-failed")}</p>
                        } else if self.loading && self.projects.is_empty() {
                            <p class={class::FOLDER_EMPTY} role="status">{self.l10n.text("projects-loading")}</p>
                        } else if self.projects.is_empty() && self.folders.is_empty() && !self.creating_folder {
                            <p class={class::FOLDER_EMPTY} data-test="projects-none">{self.l10n.text("projects-none")}</p>
                        } else {
                            {self.folders_view(ctx)}
                        }
                    </div>
                    if !self.selection.is_empty() {
                        <sockel::SelectionBar
                            testid="projects-selection"
                            count_testid="projects-selection-count"
                            count={self.selection.picked().len()}
                            label={self.l10n.msg("selection-count", &args([("count", self.selection.picked().len())]))}
                            inset=true
                            onkeydown={onlistkey}>
                            <sockel::Button node_ref={self.selection_remove.clone()} class={classes!(class::BAR_ACTION, selection_busy.then_some(class::DISABLED))} variant={sockel::ButtonVariant::Danger} icon={html! { <icon name="trash" /> }} testid="projects-delete-selected" disabled={selection_busy} onclick={link.callback(|_: MouseEvent| Msg::ArmRemoveSelected)}>
                                {self.l10n.text("projects-delete-selected")}
                            </sockel::Button>
                        </sockel::SelectionBar>
                    }
            </Dialog>
            {self.folder_menu(ctx)}
            {self.project_menu(ctx)}
            </>
        }
    }
}
