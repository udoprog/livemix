//! The editor's menus: the row of them above the transport, and what Edit and
//! View hold.
//!
//! The transport bar used to carry the commands that act on the whole timeline
//! next to the ones that act on the playhead, about fourteen presses in a row
//! that a docked window has no width for, and it still left the most useful
//! commands -- copy, paste, select all notes, clear the selection -- reachable
//! only by a key nobody is told about. Those stand here instead, in the bar the
//! project menu already opened, under three words somebody can read.
//!
//! What moved is what fires once and is done. The transport keeps what moves
//! the playhead, the tool palette keeps what the pointer does, and the switches
//! keep their buttons as well as their rows here, because a switch is read far
//! more often than it is changed.
//!
//! Each press sends two messages rather than one, closing the menu it was made
//! in before doing the thing. A row that arms a prompt instead -- the grid
//! spacings, the remove confirm -- hangs that prompt from the button in this
//! row rather than from the row pressed, because the row goes away with the
//! menu and the button does not.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::components::{RelatedItem, RelatedToolbar};
use crate::ui::{ContextMenu, MenuRow};

use super::{Msg, Tracks};

impl Tracks {
    /// **The bar above the editor**: the project that is open, and the two
    /// menus of commands that act on the timeline as a whole.
    pub(crate) fn command_bar(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let items = vec![
            self.project_item(ctx),
            RelatedItem {
                test: "tracks-edit",
                icon: "pencil-square",
                tooltip: self.l10n.text("tracks-edit-hint"),
                label: Some(self.l10n.text("tracks-edit")),
                opens: true,
                node_ref: self.edit_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::EditMenu(true)),
                ..Default::default()
            },
            RelatedItem {
                test: "tracks-view",
                icon: "eye",
                tooltip: self.l10n.text("tracks-view-hint"),
                label: Some(self.l10n.text("tracks-view")),
                opens: true,
                node_ref: self.view_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::ViewMenu(true)),
                ..Default::default()
            },
        ];

        html! {
            <>
                <RelatedToolbar
                    label={self.l10n.text("tracks-menus-label")}
                    host={ctx.props().menus.clone()}
                    {items}
                />
                {self.project_menu(ctx)}
                {self.project_naming(ctx)}
                {self.new_project_confirm(ctx)}
                {self.projects_window(ctx)}
                {self.edit_menu(ctx)}
                {self.view_menu(ctx)}
            </>
        }
    }

    /// **What can be done to the takes and the notes.** Cut and Remove are
    /// left out rather than dimmed while nothing is selected: they are the
    /// pair that needs a subject, and a menu that offers them over an empty
    /// selection is offering a press that cannot mean anything. The rest stay
    /// and dim, so the menu does not change height as a selection comes and
    /// goes under it.
    fn edit_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.edit_menu {
            return Html::default();
        }

        let link = ctx.link();
        let picked = !self.selected.is_empty();

        let selection = picked.then(|| {
            let cut = MenuRow::new(
                "tracks-edit-cut",
                "scissors",
                self.l10n.text("tracks-cut"),
                self.l10n.text("tracks-cut-name"),
                link.batch_callback(|_: MouseEvent| vec![Msg::EditMenu(false), Msg::Cut]),
            );

            let remove = MenuRow::new(
                "tracks-edit-remove",
                "trash",
                self.l10n.text("tracks-remove"),
                self.l10n.text("tracks-remove-name"),
                link.batch_callback(|_: MouseEvent| {
                    vec![Msg::EditMenu(false), Msg::ArmRemoveTakes(true)]
                }),
            )
            .danger();

            html! {
                <menu-group>
                    {cut.render()}
                    {remove.render()}
                </menu-group>
            }
        });

        html! {
            <ContextMenu
                icon="pencil-square"
                prompt={self.l10n.text("tracks-edit")}
                anchor={self.edit_anchor.clone()}
                on_close={link.callback(|()| Msg::EditMenu(false))}
            >
                <menu-group>
                    {MenuRow::new(
                        "tracks-edit-undo",
                        "arrow-uturn-left",
                        self.l10n.text("tracks-undo"),
                        self.l10n.text("tracks-undo-name"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::EditMenu(false), Msg::Undo(false)]
                        }),
                    ).render()}
                    {MenuRow::new(
                        "tracks-edit-redo",
                        "arrow-uturn-right",
                        self.l10n.text("tracks-redo"),
                        self.l10n.text("tracks-redo-name"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::EditMenu(false), Msg::Undo(true)]
                        }),
                    ).render()}
                </menu-group>

                <separator />

                {selection}

                <separator />

                <menu-group>
                    {MenuRow::new(
                        "tracks-edit-copy",
                        "square-2-stack",
                        self.l10n.text("tracks-copy-hint"),
                        self.l10n.text("tracks-copy"),
                        link.batch_callback(|_: MouseEvent| vec![Msg::EditMenu(false), Msg::Copy]),
                    ).disabled(!picked).render()}
                    {MenuRow::new(
                        "tracks-edit-paste",
                        "clipboard",
                        self.l10n.text("tracks-paste-hint"),
                        self.l10n.text("tracks-paste"),
                        link.batch_callback(|_: MouseEvent| vec![Msg::EditMenu(false), Msg::Paste]),
                    ).disabled(self.clipboard.is_empty()).render()}
                </menu-group>

                <separator />

                <menu-group>
                    {MenuRow::new(
                        "tracks-edit-select-notes",
                        "squares-2x2",
                        self.l10n.text("tracks-select-notes-hint"),
                        self.l10n.text("tracks-select-notes"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::EditMenu(false), Msg::PickAllNotes]
                        }),
                    ).disabled(self.roll.is_none()).render()}
                    {MenuRow::new(
                        "tracks-edit-clear",
                        "x-mark",
                        self.l10n.text("tracks-clear-hint"),
                        self.l10n.text("tracks-clear"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::EditMenu(false), Msg::ClearSelection]
                        }),
                    ).disabled(!picked).render()}
                </menu-group>
            </ContextMenu>
        }
    }

    /// **How the timeline is read and moved through.** The three switches are
    /// on the transport bar as well and keep their state here, because a
    /// switch is read far more often than it is changed and this is the place
    /// it is found by name rather than by glyph. Fit is only here: its other
    /// route is a right-click on the span readout, which is not something
    /// anybody finds.
    fn view_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.view_menu {
            return Html::default();
        }

        let link = ctx.link();
        let config = self.global.tracks_config();

        html! {
            <ContextMenu
                icon="eye"
                prompt={self.l10n.text("tracks-view")}
                anchor={self.view_anchor.clone()}
                on_close={link.callback(|()| Msg::ViewMenu(false))}
            >
                <menu-group>
                    {MenuRow::new(
                        "tracks-view-snap",
                        "cursor-arrow-rays",
                        self.l10n.text("tracks-snap"),
                        self.l10n.text("tracks-snap-name"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::ViewMenu(false), Msg::ToggleSnap]
                        }),
                    ).toggle(config.snap).render()}
                    {MenuRow::new(
                        "tracks-view-grid",
                        "view-columns",
                        self.l10n.text("tracks-grid-hint"),
                        self.l10n.text("tracks-grid"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::ViewMenu(false), Msg::SnapMenu(true)]
                        }),
                    ).active(config.has_grid()).opens().render()}
                    {MenuRow::new(
                        "tracks-view-follow",
                        "viewfinder-circle",
                        self.l10n.text("tracks-follow"),
                        self.l10n.text("tracks-follow-name"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::ViewMenu(false), Msg::ToggleFollow]
                        }),
                    ).toggle(self.follow).render()}
                </menu-group>

                <separator />

                <menu-group>
                    {MenuRow::new(
                        "tracks-view-fit",
                        "arrows-pointing-out",
                        self.l10n.text("tracks-zoom-hint"),
                        self.l10n.text("tracks-zoom-fit"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::ViewMenu(false), Msg::ZoomToFit]
                        }),
                    ).render()}
                </menu-group>
            </ContextMenu>
        }
    }
}
