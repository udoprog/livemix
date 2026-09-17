//! The bar above the editor saying which project the timeline came from, and
//! the two ways of writing it back.
//!
//! Saving used to mean going to the Library and typing a name every time, even
//! to save the same project twice. Here, Save writes over what is open without
//! asking anything, and Save a copy is the one that asks -- which is also what
//! Save falls back to when nothing is open, since there is then nothing to
//! write over.

use web_sys::{HtmlInputElement, MouseEvent};
use yew::prelude::*;

use crate::components::RelatedItem;
use crate::error::{Error, Message};
use crate::ui::{ContextMenu, MenuItem, MenuRow};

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
            Some(_) => self.l10n.text("tracks-project-unnamed"),
            None => self.l10n.text("tracks-project-none"),
        }
    }

    /// **The project's place in the bar**: one control, wearing the current
    /// project's name and opening what can be done with the file behind it.
    /// The row it stands in is [`Tracks::command_bar`].
    pub(crate) fn project_item(&self, ctx: &Context<Self>) -> RelatedItem {
        RelatedItem {
            test: "tracks-project",
            icon: "folder-open",
            tooltip: self.l10n.text("tracks-project-hint"),
            label: Some(self.project_name()),
            opens: true,
            node_ref: self.project_anchor.clone(),
            onpress: ctx.link().callback(|_: MouseEvent| Msg::ProjectMenu(true)),
            ..Default::default()
        }
    }

    /// The two saves and the two exports. Save says so even where it will ask
    /// for a name first: what it means is the same either way, and a second
    /// wording for the empty desk would only be a second thing to learn.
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

        html! {
            <ContextMenu
                icon="folder-open"
                prompt={self.l10n.text("tracks-project-prompt")}
                anchor={self.project_anchor.clone()}
                on_close={link.callback(|()| Msg::ProjectMenu(false))}
            >
                <menu-group>
                    <MenuItem
                        test="tracks-project-save"
                        busy={self.saving_project}
                        onclick={link.callback(|_: MouseEvent| Msg::SaveProject)}
                    >
                        <icon name="bookmark-square" class="menu-glyph" />
                        <span>{self.l10n.text("tracks-project-save")}</span>
                    </MenuItem>
                    <MenuItem
                        test="tracks-project-save-copy"
                        opens=true
                        onclick={link.callback(|_: MouseEvent| Msg::NameCopy(true))}
                    >
                        <icon name="document-duplicate" class="menu-glyph" />
                        <span>{self.l10n.text("tracks-project-save-copy")}</span>
                    </MenuItem>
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
                    class="segmented"
                    data-test="tracks-project-copy-form"
                    onsubmit={link.callback(|e: SubmitEvent| {
                        e.prevent_default();
                        Msg::SaveCopy
                    })}
                >
                    <input
                        ref={self.naming_field.clone()}
                        class="input-text"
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
                        class={classes!("btn", "btn-primary", (!ready).then_some("disabled"))}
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
