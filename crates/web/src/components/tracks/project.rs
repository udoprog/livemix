//! The bar above the editor saying which project the timeline came from, the
//! ways of starting another or opening a saved one, and the two ways of
//! writing it back.
//!
//! Saving used to mean going to the Library and typing a name every time, even
//! to save the same project twice. Here, Save writes over what is open without
//! asking anything, and Save a copy is the one that asks -- which is also what
//! Save falls back to when nothing is open, since there is then nothing to
//! write over.
//!
//! Opening lives here too, in a window over the page listing every project in
//! its folder, rather than in the Library: what an open replaces is this
//! timeline, and this is where somebody is looking at it.

use web_sys::{HtmlInputElement, MouseEvent};
use yew::prelude::*;

use crate::class;
use crate::components::{Confirm, Projects, RelatedItem};
use crate::error::{Error, Message};
use crate::file_io;
use crate::l10n::args;
use crate::ui::{ContextMenu, MenuRow};

use super::{Msg, Tracks};

impl Tracks {
    /// Ask the desk which project the timeline is on. Asked for rather than
    /// followed from events: saving, opening, renaming and removing all move
    /// the answer, and one small request per one of those is cheaper to keep
    /// honest than a second copy of it here.
    pub(crate) fn ask_current_project(&self, ctx: &Context<Self>) {
        self.global
            .current_project(ctx.link().callback(Msg::CurrentProject));
    }

    /// What the editor calls the project it is on, saying so plainly when it
    /// is on none rather than standing an empty space where a name goes.
    fn project_name(&self) -> AttrValue {
        match &self.current_project {
            Some(project) if !project.name.trim().is_empty() => {
                AttrValue::from(project.name.clone())
            }
            Some(_) => self.l10n.text("tracks-project-unnamed").into(),
            None => self.l10n.text("tracks-project-none").into(),
        }
    }

    /// **The project's place in the bar**: one control, wearing the current
    /// project's name and opening what can be done with the file behind it.
    /// The row it stands in is [`Tracks::command_bar`].
    pub(crate) fn project_item(&self, ctx: &Context<Self>) -> RelatedItem {
        RelatedItem {
            test: "tracks-project",
            icon: "folder-open",
            tooltip: self.l10n.text("tracks-project-hint").into(),
            label: Some(self.project_name()),
            opens: true,
            node_ref: self.project_anchor.clone(),
            onpress: ctx.link().callback(|_: MouseEvent| Msg::ProjectMenu(true)),
            ..Default::default()
        }
    }

    /// Starting, opening and importing, the two saves and the project file,
    /// and the two exports of audio. Save says so
    /// even where it will ask for a name first: what it means is the same
    /// either way, and a second wording for the empty desk would only be a
    /// second thing to learn.
    ///
    /// New project greys out while a lane is writing a take, because the desk
    /// refuses to clear the timeline from under it then. Open stays live: the
    /// window it opens says the same about each project, and is still the
    /// place to rename or file one while recording.
    ///
    /// Exporting sits under the same word because it is the same question --
    /// what leaves this desk as a file -- and Export takes is left out rather
    /// than dimmed with nothing selected, the way Cut and Remove are under
    /// Edit.
    pub(crate) fn project_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.project_menu {
            return Html::default();
        }

        let link = ctx.link();
        let recording = self.lane_is_recording();

        html! {
            <ContextMenu
                icon="folder-open"
                prompt={self.l10n.text("tracks-project-prompt")}
                anchor={self.project_anchor.clone()}
                on_close={link.callback(|()| Msg::ProjectMenu(false))}
            >
                <menu-group>
                    <sockel::MenuItem
                        testid="tracks-project-new"
                        haspopup="menu"
                        disabled={recording}
                        busy={self.starting_project}
                        title={recording.then(|| self.l10n.text("tracks-project-new-recording"))}
                        onclick={link.callback(|_: MouseEvent| Msg::ArmNewProject(true))}
                        icon={html! { <icon name="document-plus" class={class::MENU_GLYPH} /> }}
                    >
                        {self.l10n.text("tracks-project-new")}
                    </sockel::MenuItem>
                    <sockel::MenuItem
                        testid="tracks-project-open"
                        haspopup="menu"
                        onclick={link.callback(|_: MouseEvent| Msg::OpenProjects(true))}
                        icon={html! { <icon name="folder-open" class={class::MENU_GLYPH} /> }}
                    >
                        {self.l10n.text("tracks-project-open")}
                    </sockel::MenuItem>
                    <sockel::MenuItem
                        testid="tracks-project-close"
                        haspopup="menu"
                        disabled={recording || self.current_project.is_none()}
                        busy={self.starting_project}
                        title={if recording { self.l10n.text("tracks-project-new-recording") } else if self.current_project.is_none() { self.l10n.text("tracks-project-close-none") } else { self.l10n.text("tracks-project-close-hint") }}
                        onclick={link.callback(|_: MouseEvent| Msg::ArmCloseProject(true))}
                        icon={html! { <icon name="x-circle" class={class::MENU_GLYPH} /> }}
                    >
                        {self.l10n.text("tracks-project-close")}
                    </sockel::MenuItem>
                    <sockel::MenuItem
                        testid="tracks-project-import-file"
                        haspopup="menu"
                        title={self.l10n.text("tracks-project-import-file-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::ImportProjectFile)}
                        icon={html! { <icon name="document-arrow-up" class={class::MENU_GLYPH} /> }}
                    >
                        {self.l10n.text("tracks-project-import-file")}
                    </sockel::MenuItem>
                </menu-group>

                <separator />

                <menu-group>
                    <sockel::MenuItem
                        testid="tracks-project-save"
                        busy={self.saving_project}
                        onclick={link.callback(|_: MouseEvent| Msg::SaveProject)}
                        icon={html! { <icon name="bookmark-square" class={class::MENU_GLYPH} /> }}
                    >
                        {self.l10n.text("tracks-project-save")}
                    </sockel::MenuItem>
                    <sockel::MenuItem
                        testid="tracks-project-save-copy"
                        haspopup="menu"
                        onclick={link.callback(|_: MouseEvent| Msg::NameCopy(true))}
                        icon={html! { <icon name="document-duplicate" class={class::MENU_GLYPH} /> }}
                    >
                        {self.l10n.text("tracks-project-save-copy")}
                    </sockel::MenuItem>
                    <sockel::MenuItem
                        testid="tracks-project-export-file"
                        busy={self.exporting_project}
                        title={self.l10n.text("tracks-project-export-file-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::ExportProjectFile)}
                        icon={html! { <icon name="document-arrow-down" class={class::MENU_GLYPH} /> }}
                    >
                        {self.l10n.text("tracks-project-export-file")}
                    </sockel::MenuItem>
                </menu-group>

                <separator />

                <menu-group>
                    {MenuRow::new(
                        "tracks-project-export",
                        "arrow-down-tray",
                        self.l10n.text("tracks-export-hint"),
                        self.l10n.text("tracks-export"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::ProjectMenu(false), Msg::Export(false)]
                        }),
                    ).render()}
                    if !self.selected.is_empty() {
                        {MenuRow::new(
                            "tracks-project-export-takes",
                            "arrow-down-on-square",
                            self.l10n.text("tracks-export-takes-hint"),
                            self.l10n.text("tracks-export-takes"),
                            link.batch_callback(|_: MouseEvent| {
                                vec![Msg::ProjectMenu(false), Msg::Export(true)]
                            }),
                        ).render()}
                    }
                </menu-group>
            </ContextMenu>
        }
    }

    /// **Whether any lane is still writing a take**, which is when the desk
    /// refuses to clear the timeline.
    fn lane_is_recording(&self) -> bool {
        self.global
            .tracks()
            .borrow()
            .values()
            .any(|track| track.snippets.values().any(|snippet| snippet.recording))
    }

    /// The warning before a new project, hung from the project's place in the
    /// bar because the menu that asked for it has closed. It is asked every
    /// time, the way opening a project asks: the desk does not know what has
    /// changed since the last save, so it cannot tell the times it is safe
    /// from the times it is not.
    pub(crate) fn new_project_confirm(&self, ctx: &Context<Self>) -> Html {
        if !self.confirm_new_project {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <Confirm
                icon="document-plus"
                prompt={self.l10n.text("tracks-project-new-prompt")}
                cost={self.l10n.text(if self.keep_layout { "tracks-project-new-cost-keep" } else { "tracks-project-new-cost" })}
                action={self.l10n.text("tracks-project-new-action")}
                anchor={self.project_anchor.clone()}
                onconfirm={link.callback(|()| Msg::NewProject)}
                oncancel={link.callback(|()| Msg::ArmNewProject(false))}
                test="tracks-project-new-confirm"
            >
                {MenuRow::new(
                    "tracks-project-new-keep-layout",
                    "queue-list",
                    self.l10n.text("tracks-project-new-keep-layout-hint"),
                    self.l10n.text("tracks-project-new-keep-layout"),
                    link.callback(|_: MouseEvent| Msg::KeepLayout),
                )
                .toggle(self.keep_layout)
                .render()}
            </Confirm>
        }
    }

    /// The window listing the projects to open, while it is standing open --
    /// asking for a file to import as it opens when that is what it was
    /// opened for, so an import from this menu ends where the imported
    /// project is listed, or where it says why it could not be.
    pub(crate) fn projects_window(&self, ctx: &Context<Self>) -> Html {
        if !self.opening_projects {
            return Html::default();
        }

        html! {
            <Projects
                import={self.importing_project}
                on_close={ctx.link().callback(|()| Msg::OpenProjects(false))}
            />
        }
    }

    /// Ask the desk for what is on the timeline as a project file.
    pub(crate) fn export_project_file(&mut self, ctx: &Context<Self>) {
        self.project_menu = false;

        if self.exporting_project {
            return;
        }

        self.exporting_project = true;
        self.global
            .export_project(ctx.link().callback(Msg::ProjectFileExported));
    }

    /// Hand the project file the desk wrote to the browser to save, named
    /// after the project -- or plainly as a project where the timeline came
    /// from none.
    pub(crate) fn project_file_exported(&mut self, response: api::ExportProjectResponse) {
        self.exporting_project = false;

        if response.json.is_empty() {
            self.errors.emit(Error::new(
                Message::UpdatingProject,
                self.l10n.text("tracks-project-export-file-failed"),
            ));
            return;
        }

        let mut name = file_io::file_name(&response.name);

        if name.is_empty() {
            name = file_io::file_name(&self.l10n.text("tracks-project-export-file-unnamed"));
        }

        if let Err(error) =
            file_io::download_text(&format!("{name}.json"), "application/json", &response.json)
        {
            self.errors
                .emit(Error::new(Message::UpdatingProject, format!("{error:?}")));
        }
    }

    /// Whether a new project keeps the lanes, as the desk remembers it was last
    /// chosen. Off until somebody ticks it.
    pub(crate) fn stored_keep_layout(&self) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::ConfigKey::field(api::ConfigField::KeepLayout))
            .and_then(api::Value::as_bool)
            .unwrap_or(false)
    }

    /// The warning before closing the open project, which clears the
    /// timeline and leaves the desk on no project.
    pub(crate) fn close_project_confirm(&self, ctx: &Context<Self>) -> Html {
        let Some(project) = self
            .current_project
            .as_ref()
            .filter(|_| self.confirm_close_project)
        else {
            return Html::default();
        };

        let link = ctx.link();

        html! {
            <Confirm
                icon="x-circle"
                prompt={self.l10n.msg("tracks-project-close-prompt", &args([("name", project.name.clone())]))}
                cost={self.l10n.text("tracks-project-close-cost")}
                action={self.l10n.text("tracks-project-close")}
                anchor={self.project_anchor.clone()}
                onconfirm={link.callback(|()| Msg::CloseProject)}
                oncancel={link.callback(|()| Msg::ArmCloseProject(false))}
                test="tracks-project-close-confirm"
            />
        }
    }

    pub(crate) fn close_project(&mut self, ctx: &Context<Self>) {
        self.confirm_close_project = false;

        if self.starting_project {
            return;
        }

        self.starting_project = true;
        self.global
            .new_project(false, ctx.link().callback(Msg::NewProjectStarted));
    }

    /// Clear the timeline for a new project, once the warning was agreed to.
    pub(crate) fn new_project(&mut self, ctx: &Context<Self>) {
        self.confirm_new_project = false;

        if self.starting_project {
            return;
        }

        self.starting_project = true;

        self.global.new_project(
            self.keep_layout,
            ctx.link().callback(Msg::NewProjectStarted),
        );
    }

    /// What came back from starting a new project: nothing to do but ask
    /// again which project the desk is on when it worked, and say why not when
    /// it did not.
    pub(crate) fn new_project_started(
        &mut self,
        ctx: &Context<Self>,
        response: api::ProjectResponse,
    ) {
        self.starting_project = false;

        if !response.ok {
            let key = match response.refusal {
                Some(api::ProjectRefusal::Recording) => "tracks-project-new-refused-recording",
                Some(api::ProjectRefusal::Missing) | Some(api::ProjectRefusal::Name) | None => {
                    "tracks-project-new-refused-failed"
                }
            };

            self.errors
                .emit(Error::new(Message::UpdatingProject, self.l10n.text(key)));
        }

        self.ask_current_project(ctx);
    }

    /// The name a copy is asked for. It opens empty rather than holding the
    /// current name: saving under a name already taken writes over that
    /// project, so a prefilled name would make the one press that is supposed
    /// to make a second project replace the first instead.
    ///
    /// **The field is left holding its own text rather than being written back
    /// from here on every render.** This editor repaints on every frame the
    /// desk samples, and a `value` set from state on each of those would retype
    /// over a hand mid-word whenever a repaint landed between a keystroke and
    /// the message carrying it. What is typed is read off the field itself when
    /// the save is made; the copy kept here only decides whether the button is
    /// live.
    pub(crate) fn project_naming(&self, ctx: &Context<Self>) -> Html {
        let Some(name) = self.naming.clone() else {
            return Html::default();
        };

        let link = ctx.link();
        let ready = !name.trim().is_empty() && !self.saving_project;

        html! {
            <ContextMenu
                icon="document-duplicate"
                prompt={self.l10n.text("tracks-project-copy-prompt")}
                anchor={self.project_anchor.clone()}
                on_close={link.callback(|()| Msg::NameCopy(false))}
            >
                <form
                    class={class::SEGMENTED}
                    data-test="tracks-project-copy-form"
                    onsubmit={link.callback(|e: SubmitEvent| {
                        e.prevent_default();
                        Msg::SaveCopy
                    })}
                >
                    <input
                        ref={self.naming_field.clone()}
                        class={class::INPUT_TEXT}
                        type="text"
                        data-test="tracks-project-copy-field"
                        aria-label={self.l10n.text("tracks-project-copy-name")}
                        placeholder={self.l10n.text("tracks-project-copy-placeholder")}
                        oninput={link.callback(|e: InputEvent| {
                            Msg::SetCopyName(e.target_unchecked_into::<HtmlInputElement>().value())
                        })}
                    />
                    <button
                        type="submit"
                        class={classes!(sockel::class::BUTTON, sockel::class::PRIMARY, (!ready).then_some(class::DISABLED))}
                        disabled={!ready}
                        aria-busy={self.saving_project.to_string()}
                        data-test="tracks-project-copy-save"
                    >
                        {self.l10n.text("tracks-project-copy-save")}
                    </button>
                </form>
            </ContextMenu>
        }
    }

    /// Put the hand in the name field the moment it is asked for, so a copy is
    /// a press and a name rather than a press, a click and a name.
    ///
    /// Once, when the prompt opens. Focusing on every render would drag the
    /// hand back out of whatever it moved to -- the save button beside the
    /// field, for one -- on the next frame this editor repaints.
    pub(crate) fn focus_naming(&mut self) {
        if !self.naming_wants_focus {
            return;
        }

        let Some(field) = self.naming_field.cast::<HtmlInputElement>() else {
            return;
        };

        self.naming_wants_focus = false;
        _ = field.focus();
    }

    /// Write the timeline back over the project it came from. With nothing
    /// open there is nothing to write over, so this asks for a name instead --
    /// which is Save a copy, reached by the press somebody already made.
    pub(crate) fn save_project(&mut self, ctx: &Context<Self>) {
        self.project_menu = false;

        if self.current_project.is_none() {
            self.name_copy(true);
            return;
        }

        if self.saving_project {
            return;
        }

        self.saving_project = true;

        self.global
            .save_current_project(ctx.link().callback(Msg::ProjectSaved));
    }

    /// Open or close the prompt asking a copy's name, putting the hand in the
    /// field as it opens.
    pub(crate) fn name_copy(&mut self, open: bool) {
        self.project_menu = false;
        self.naming = open.then(String::new);
        self.naming_wants_focus = open;
    }

    /// Save what is on the timeline under a new name, which then becomes the
    /// project the editor is on.
    ///
    /// The name is read off the field rather than out of state, so a keystroke
    /// still travelling when the press landed is in what gets saved.
    pub(crate) fn save_project_copy(&mut self, ctx: &Context<Self>) {
        if self.naming.is_none() {
            return;
        }

        let name = self
            .naming_field
            .cast::<HtmlInputElement>()
            .map(|field| field.value())
            .or_else(|| self.naming.clone())
            .unwrap_or_default()
            .trim()
            .to_owned();

        if name.is_empty() || self.saving_project {
            return;
        }

        self.saving_project = true;

        self.global
            .save_project(name, ctx.link().callback(Msg::ProjectSaved));
    }

    /// What came back from either save. An empty identifier is the desk saying
    /// it wrote nothing -- a blank name, or a project removed out from under
    /// this browser -- and the prompt stays open over the name that failed
    /// rather than closing as though it had worked.
    pub(crate) fn project_saved(&mut self, ctx: &Context<Self>, project_id: api::ProjectId) {
        self.saving_project = false;

        if project_id.is_empty() {
            self.errors.emit(Error::new(
                Message::UpdatingProject,
                self.l10n.text("tracks-project-save-failed"),
            ));
        } else {
            self.naming = None;
        }

        self.ask_current_project(ctx);
    }
}
