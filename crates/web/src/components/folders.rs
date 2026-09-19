//! **Folders to file things in**, drawn the same way wherever they are: the
//! Library files recordings in them and the Open project window files
//! projects. A folder is only a name the things filed in it share, so the host
//! owns the list of names and what is in each; these are the pieces that draw
//! one folder, the menu on it, and the field that names one.
//!
//! Something is filed by carrying it onto a folder: the host names the kind
//! of drag its rows start, and a folder takes only that kind.
//!
//! Every handle the suite takes hold of is the host's `test` prefix followed by
//! the same suffix in both windows, so one reading of the Library's folders is
//! a reading of the projects' folders too.

use wasm_bindgen::JsCast;
use web_sys::{DragEvent, HtmlInputElement, KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::L10n;
use crate::ui::{ContextMenu, MenuItem};

/// Whether `name` can be given to a folder: not blank, not the name it
/// already has, and not the name of another folder.
pub(crate) fn valid_folder_name(name: &str, previous: Option<&str>, folders: &[String]) -> bool {
    let name = name.trim();
    !name.is_empty() && previous != Some(name) && !folders.iter().any(|folder| folder == name)
}

/// Every folder name in use, once each and in order, leaving out the unfiled
/// one: what is filed plus the folders somebody made and has not filed
/// anything in yet.
pub(crate) fn folder_names<'a>(
    filed: impl IntoIterator<Item = &'a str>,
    made: &[String],
) -> Vec<String> {
    let mut folders = filed
        .into_iter()
        .filter(|folder| !folder.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();

    folders.extend(made.iter().cloned());
    folders.sort_unstable();
    folders.dedup();
    folders
}

#[derive(Properties, PartialEq)]
pub(crate) struct FolderProps {
    /// The host's prefix for every handle the suite takes hold of.
    pub(crate) test: AttrValue,
    /// The folder's name, empty for the unfiled one.
    pub(crate) folder: AttrValue,
    /// What the folder is called on screen, which for the unfiled one is not
    /// its name.
    pub(crate) label: AttrValue,
    pub(crate) count: usize,
    pub(crate) expanded: bool,
    pub(crate) selected: bool,
    pub(crate) ontoggle: Callback<()>,
    /// Where the folder's menu was asked for. The unfiled folder has none.
    pub(crate) onmenu: Callback<(f64, f64)>,
    /// The kind of drag the host's rows start, the only kind this folder
    /// takes.
    pub(crate) carries: &'static str,
    /// What was carried onto the folder, as the row that started the drag
    /// wrote it.
    pub(crate) onfile: Callback<String>,
    pub(crate) children: Children,
}

/// Whether a drag carries `kind`. Read from the kinds rather than the data,
/// which a browser keeps back until the drop.
fn carries(event: &DragEvent, kind: &str) -> bool {
    event.data_transfer().is_some_and(|data| {
        data.types()
            .iter()
            .any(|carried| carried.as_string().as_deref() == Some(kind))
    })
}

/// **One folder**: a heading that opens and closes it, a menu for renaming
/// and removing it, and what is filed in it underneath. The whole of it takes
/// a row carried onto it, open or closed, and says so while one is over it.
#[function_component]
pub(crate) fn Folder(props: &FolderProps) -> Html {
    let l10n = use_ctx::<L10n>();
    let test = &props.test;
    let unfiled = props.folder.is_empty();
    let over = use_state_eq(|| false);
    let section = use_node_ref();

    let ondragover = {
        let over = over.clone();
        let kind = props.carries;
        Callback::from(move |event: DragEvent| {
            if carries(&event, kind) {
                event.prevent_default();

                if let Some(data) = event.data_transfer() {
                    data.set_drop_effect("move");
                }

                over.set(true);
            }
        })
    };

    let ondragleave = {
        let over = over.clone();
        let section = section.clone();
        Callback::from(move |event: DragEvent| {
            let inside =
                section
                    .get()
                    .zip(event.related_target())
                    .is_some_and(|(section, target)| {
                        section.contains(target.dyn_ref::<web_sys::Node>())
                    });

            if !inside {
                over.set(false);
            }
        })
    };

    let ondrop = {
        let over = over.clone();
        let kind = props.carries;
        let onfile = props.onfile.clone();
        Callback::from(move |event: DragEvent| {
            over.set(false);

            if !carries(&event, kind) {
                return;
            }

            event.prevent_default();

            if let Some(carried) = event
                .data_transfer()
                .and_then(|data| data.get_data(kind).ok())
            {
                onfile.emit(carried);
            }
        })
    };

    let ontoggle = {
        let ontoggle = props.ontoggle.clone();
        Callback::from(move |_: MouseEvent| ontoggle.emit(()))
    };

    let onmenu = {
        let onmenu = props.onmenu.clone();
        Callback::from(move |event: MouseEvent| {
            onmenu.emit((event.client_x() as f64, event.client_y() as f64))
        })
    };

    let select = if unfiled {
        format!("{test}-select-unfiled")
    } else {
        format!("{test}-select-folder")
    };

    html! {
        <section ref={section} class={classes!("folder", props.selected.then_some("selected"), over.then_some("drop-target"))} data-test={format!("{test}-folder-item")} data-folder={props.folder.clone()} {ondragover} {ondragleave} {ondrop}>
            <div class="folder-heading">
                <button type="button" class="folder-toggle" data-test={select} aria-expanded={props.expanded.to_string()} onclick={ontoggle}>
                    <icon name={if props.expanded { "chevron-down" } else { "chevron-right" }} />
                    <icon name={if props.expanded { "folder-open" } else { "folder" }} />
                    <span class="folder-label">{props.label.clone()}</span>
                    <span class="folder-count">{props.count}</span>
                </button>
                if !unfiled {
                    <button type="button" class="btn folder-more" data-test={format!("{test}-folder-menu")} aria-label={l10n.text("folder-actions")} title={l10n.text("folder-actions")} aria-haspopup="menu" onclick={onmenu}>
                        <icon name="ellipsis-horizontal" />
                    </button>
                }
            </div>
            if props.expanded {
                <div class="folder-items">
                    {props.children.clone()}
                    if props.count == 0 {
                        <p class="folder-empty">{l10n.text("folder-empty")}</p>
                    }
                </div>
            }
        </section>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct FolderMenuProps {
    pub(crate) test: AttrValue,
    pub(crate) folder: AttrValue,
    pub(crate) at: (f64, f64),
    /// What removing the folder does to what is filed in it, which differs
    /// with what is filed.
    pub(crate) remove_hint: AttrValue,
    pub(crate) onrename: Callback<()>,
    pub(crate) onremove: Callback<()>,
    pub(crate) onclose: Callback<()>,
}

/// **What can be done to one folder.** Removing it unfiles what is in it
/// rather than removing that too, so it is not behind a warning.
#[function_component]
pub(crate) fn FolderMenu(props: &FolderMenuProps) -> Html {
    let l10n = use_ctx::<L10n>();
    let test = &props.test;

    let onrename = {
        let onrename = props.onrename.clone();
        Callback::from(move |_: MouseEvent| onrename.emit(()))
    };

    let onremove = {
        let onremove = props.onremove.clone();
        Callback::from(move |_: MouseEvent| onremove.emit(()))
    };

    html! {
        <ContextMenu icon="folder" at={Some(props.at)} on_close={props.onclose.clone()} prompt={props.folder.clone()}>
            <MenuItem test={AttrValue::from(format!("{test}-rename-folder"))} onclick={onrename}>
                <icon name="pencil" class="menu-glyph" aria-hidden="true" />{l10n.text("folder-rename")}
            </MenuItem>
            <MenuItem test={AttrValue::from(format!("{test}-remove-folder"))} title={props.remove_hint.clone()} onclick={onremove}>
                <icon name="folder-minus" class="menu-glyph" aria-hidden="true" />{l10n.text("folder-remove")}
            </MenuItem>
        </ContextMenu>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct FolderEditorProps {
    pub(crate) test: AttrValue,
    /// Whether this renames a folder rather than making one, which the suite
    /// tells apart by the field's handle.
    pub(crate) renaming: bool,
    pub(crate) value: AttrValue,
    pub(crate) valid: bool,
    /// The field's text whenever it changes, typed or not: a field the host
    /// has not heard from is put back to the host's value on its next redraw.
    pub(crate) oninput: Callback<String>,
    pub(crate) onsubmit: Callback<()>,
    pub(crate) oncancel: Callback<()>,
}

/// **The field a folder is named in**, for making one or renaming one.
/// Escape leaves it without naming anything.
#[function_component]
pub(crate) fn FolderEditor(props: &FolderEditorProps) -> Html {
    let l10n = use_ctx::<L10n>();
    let test = &props.test;

    let onsubmit = {
        let onsubmit = props.onsubmit.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            onsubmit.emit(());
        })
    };

    let oninput = {
        let oninput = props.oninput.clone();
        Callback::from(move |event: InputEvent| {
            oninput.emit(event.target_unchecked_into::<HtmlInputElement>().value())
        })
    };

    let onchange = {
        let oninput = props.oninput.clone();
        Callback::from(move |event: Event| {
            oninput.emit(event.target_unchecked_into::<HtmlInputElement>().value())
        })
    };

    let onkeydown = {
        let oncancel = props.oncancel.clone();
        Callback::from(move |event: KeyboardEvent| {
            if event.key() == "Escape" {
                event.prevent_default();
                event.stop_propagation();
                oncancel.emit(());
            }
        })
    };

    let oncancel = {
        let oncancel = props.oncancel.clone();
        Callback::from(move |_: MouseEvent| oncancel.emit(()))
    };

    let field = if props.renaming {
        format!("{test}-folder-name")
    } else {
        format!("{test}-new-folder")
    };

    html! {
        <form class="folder-editor" data-test={format!("{test}-folder-editor")} {onsubmit}>
            <icon name="folder-plus" />
            <input class="input-text" type="text" data-test={field} aria-label={l10n.text("folder-name")} placeholder={l10n.text("folder-name")} value={props.value.clone()} {oninput} {onchange} {onkeydown} />
            <button type="submit" class={classes!("btn", "btn-primary", (!props.valid).then_some("disabled"))} disabled={!props.valid} data-test={format!("{test}-create-folder")} aria-label={l10n.text("folder-save")} title={l10n.text("folder-save")}><icon name="check" /></button>
            <button type="button" class="btn" data-test={format!("{test}-cancel-folder")} aria-label={l10n.text("cancel")} title={l10n.text("cancel")} onclick={oncancel}><icon name="x-mark" /></button>
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_do_not_allow_empty_duplicate_or_noop_edits() {
        let folders = vec!["Session one".to_string(), "Session two".to_string()];
        assert!(!valid_folder_name("  ", None, &folders));
        assert!(!valid_folder_name(" Session two ", None, &folders));
        assert!(!valid_folder_name(
            " Session one ",
            Some("Session one"),
            &folders
        ));
        assert!(valid_folder_name(
            " Session three ",
            Some("Session one"),
            &folders
        ));
    }

    #[test]
    fn folder_names_leave_out_unfiled_and_repeat_nothing() {
        let made = vec!["Later".to_string(), "Gigs".to_string()];
        let names = folder_names(["", "Gigs", "Demos", "Gigs"], &made);
        assert_eq!(names, ["Demos", "Gigs", "Later"]);
    }
}
