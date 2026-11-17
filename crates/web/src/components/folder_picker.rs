use sockel::{Align, Gap, Justify, cluster, stack};
use yew::prelude::*;

use crate::class;
use crate::components::folders::{
    ExplorerNav, ExplorerSearchChoice, Folder, folder_leaf, parent_folder,
};
use crate::components::{Choice, Dialog, InlineToggle, PageMenu};
use crate::ctx::use_ctx;
use crate::l10n::{Phrases, args};
use crate::state::Global;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) test: AttrValue,
    /// Where the picker opens: a path on the desk's machine, or nothing for
    /// the top of it.
    pub(crate) path: AttrValue,
    pub(crate) prompt: AttrValue,
    /// The chosen folder, as a path on the desk's machine.
    pub(crate) onchoose: Callback<String>,
    pub(crate) on_close: Callback<()>,
}

/// **A folder on the desk's own machine, picked by browsing to it** in the
/// same dialog, path, search and folder rows as Projects and the Library, with
/// the user's own folders down the side, since a browser cannot hand the desk
/// a path of its own.
#[function_component]
pub(crate) fn FolderPicker(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();

    let listed = use_state_eq(|| None::<api::ListFoldersResponse>);
    let search = use_state_eq(String::new);
    let show_hidden = use_state_eq(|| false);

    let open = {
        let listed = listed.clone();
        let search = search.clone();

        Callback::from(move |folder: String| {
            search.set(String::new());

            let listed = listed.clone();
            global.list_folders(
                folder,
                Callback::from(move |response| listed.set(Some(response))),
            );
        })
    };

    {
        let open = open.clone();
        let path = props.path.to_string();
        use_effect_with((), move |()| open.emit(folder_of(&path)));
    }

    let test = &props.test;

    let (folder, path, folders, refusal) = match &*listed {
        Some(listed) => (
            listed.folder.clone(),
            Some(listed.path.clone()),
            listed.folders.clone(),
            listed.refusal,
        ),
        None => (folder_of(&props.path), None, Vec::new(), None),
    };

    let within_hidden = folder.split('/').any(is_hidden);

    let folders = folders
        .into_iter()
        .filter(|child| *show_hidden || within_hidden || !is_hidden(folder_leaf(child)))
        .collect::<Vec<_>>();

    let rows = folders.iter().map(|child| {
        let open_child = {
            let open = open.clone();
            let child = child.clone();
            Callback::from(move |()| open.emit(child.clone()))
        };

        let open_parent = {
            let open = open.clone();
            let parent = parent_folder(&folder).to_owned();
            Callback::from(move |()| open.emit(parent.clone()))
        };

        html! {
            <Folder
                key={child.clone()}
                test={test.clone()}
                folder={child.clone()}
                label={folder_leaf(child).to_owned()}
                expanded=false
                selected=false
                ontoggle={open_child}
                onparent={open_parent}
            />
        }
    });

    let note = if listed.is_none() {
        Some(l10n.text("folder-picker-reading"))
    } else if refusal.is_some() {
        Some(l10n.text("folder-picker-unreadable"))
    } else if folders.is_empty() {
        Some(l10n.text("folder-picker-empty"))
    } else {
        None
    };

    let onchoose = {
        let onchoose = props.onchoose.clone();
        let on_close = props.on_close.clone();
        let path = path.clone();

        Callback::from(move |_: MouseEvent| {
            if let Some(path) = &path {
                onchoose.emit(path.clone());
                on_close.emit(());
            }
        })
    };

    let onchoose_search = {
        let open = open.clone();

        Callback::from(move |choice| {
            if let ExplorerSearchChoice::Folder(folder) = choice {
                open.emit(folder);
            }
        })
    };

    let places = listed
        .as_ref()
        .map(|listed| listed.places.clone())
        .unwrap_or_default();

    let here = places
        .iter()
        .any(|place| place.folder == folder)
        .then(|| folder.clone());

    let place_choices = places
        .iter()
        .map(|place| {
            let (label, glyph) = place_label(place.kind);

            Choice::new(Some(place.folder.clone()), l10n.text(label))
                .glyph(html! { <icon name={glyph} class={class::MENU_GLYPH} aria-hidden="true" /> })
                .key(place_key(place.kind))
        })
        .collect::<Vec<_>>();

    let onplace = {
        let open = open.clone();

        Callback::from(move |place: Option<String>| {
            if let Some(place) = place {
                open.emit(place);
            }
        })
    };

    html! {
        <Dialog
            test={test.clone()}
            icon="folder-open"
            title={props.prompt.clone()}
            class={class::FOLDER_PICKER}
            actions={html! {
                <InlineToggle
                    test={format!("{test}-hidden")}
                    pressed={*show_hidden}
                    title={l10n.text("folder-picker-hidden")}
                    onclick={{
                        let show_hidden = show_hidden.clone();
                        Callback::from(move |_: MouseEvent| show_hidden.set(!*show_hidden))
                    }}
                >
                    <icon name={if *show_hidden { "eye" } else { "eye-slash" }} />
                </InlineToggle>
            }}
            on_close={props.on_close.clone()}
        >
            <div class={classes!(cluster(Gap::Medium, Justify::Start, Align::Stretch, false, false), class::FOLDER_PICKER_BODY)}>
            if !place_choices.is_empty() {
                <PageMenu<Option<String>>
                    class={class::FOLDER_PICKER_PLACES}
                    test={format!("{test}-places")}
                    current={here}
                    options={place_choices}
                    prompt={l10n.text("folder-picker-places")}
                    standing=true
                    onchange={onplace}
                />
            }
            <div class={classes!(stack(Gap::None), class::FOLDER_PICKER_BROWSE)}>
            <ExplorerNav
                test={test.clone()}
                folder={folder.clone()}
                search={(*search).clone()}
                folders={folders.clone()}
                onopen={open.clone()}
                onchoose={onchoose_search}
                onsearch={Callback::from(move |text| search.set(text))}
                search_label={l10n.text("folder-picker-search")}
            />
            <div class={class::FOLDER_PICKER_LIST} data-test={format!("{test}-list")}>
                if let Some(note) = note {
                    <p class={class::FOLDER_PICKER_NOTE} data-test={format!("{test}-note")}>{note}</p>
                }
                {for rows}
            </div>
            </div>
            </div>
            <div class={classes!(cluster(Gap::Normal, Justify::End, Align::Stretch, false, false), sockel::class::DIALOG_FOOT)}>
            <button
                type="button"
                class={classes!(sockel::class::BUTTON, class::FOLDER_PICKER_CHOOSE, path.is_none().then_some(class::DISABLED))}
                data-test={format!("{test}-choose")}
                disabled={path.is_none()}
                title={path.clone()}
                onclick={onchoose}
            >
                <icon name="check" />
                <span class={class::FOLDER_PICKER_CHOOSE_NAME}>{l10n.msg("folder-picker-choose", &args([("name", if folder.is_empty() { "/" } else { folder_leaf(&folder) })]))}</span>
            </button>
            </div>
        </Dialog>
    }
}

/// What a place is called and the glyph it wears.
fn place_label(kind: api::PlaceKind) -> (&'static str, &'static str) {
    match kind {
        api::PlaceKind::Home => ("folder-place-home", "home"),
        api::PlaceKind::Desktop => ("folder-place-desktop", "computer-desktop"),
        api::PlaceKind::Documents => ("folder-place-documents", "document-text"),
        api::PlaceKind::Downloads => ("folder-place-downloads", "arrow-down-tray"),
        api::PlaceKind::Music => ("folder-place-music", "musical-note"),
        api::PlaceKind::Pictures => ("folder-place-pictures", "photo"),
        api::PlaceKind::Videos => ("folder-place-videos", "film"),
    }
}

/// The key a place's row is found by.
fn place_key(kind: api::PlaceKind) -> &'static str {
    match kind {
        api::PlaceKind::Home => "home",
        api::PlaceKind::Desktop => "desktop",
        api::PlaceKind::Documents => "documents",
        api::PlaceKind::Downloads => "downloads",
        api::PlaceKind::Music => "music",
        api::PlaceKind::Pictures => "pictures",
        api::PlaceKind::Videos => "videos",
    }
}

/// Whether a folder is hidden by its name, as the desk's own file browser
/// would hide it.
fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// A path on the desk's machine as the desk names its folders.
fn folder_of(path: &str) -> String {
    path.replace('\\', "/").trim_matches('/').to_owned()
}
