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

use musli::{Decode, Encode};
use sockel::{Align, ClusterProps, Gap, Justify};
use wasm_bindgen::JsCast;
use web_sys::{DragEvent, KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::class;
use crate::components::Confirm;
use crate::components::name_editor::NameEditor;
use crate::ctx::use_ctx;
use crate::l10n::{Phrases, args};
use crate::ui::{ContextMenu, Landing, walk_rows};

/// The part of an explorer that belongs to a session.  Folder contents are
/// already the desk's state; this makes two views agree on where and how they
/// are reading those contents.
#[derive(Debug, Default, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct ExplorerState {
    pub(crate) version: u32,
    pub(crate) folder: String,
    pub(crate) search: String,
    pub(crate) selected: Vec<String>,
}

pub(crate) const EXPLORER_VERSION: u32 = 1;

impl ExplorerState {
    /// Reject malformed or unsupported envelopes as a whole at load time.
    pub(crate) fn decode(value: &api::Value) -> Option<Self> {
        use api::ValueExt;
        let Some(state) = value.decode::<Self>() else {
            tracing::warn!("ignoring malformed explorer state");
            return None;
        };
        if state.version != EXPLORER_VERSION {
            tracing::warn!(
                version = state.version,
                "ignoring unsupported explorer state"
            );
            return None;
        }
        Some(state)
    }
}

pub(crate) fn explorer_key(host: api::ConfigField) -> api::ConfigKey {
    api::ConfigKey::field(api::ConfigField::Explorer).with_field(host)
}

#[derive(Properties, PartialEq)]
pub(crate) struct ExplorerNavProps {
    pub(crate) test: AttrValue,
    pub(crate) folder: AttrValue,
    pub(crate) search: AttrValue,
    pub(crate) folders: Vec<String>,
    #[prop_or_default]
    pub(crate) contents: Vec<ExplorerSearchContent>,
    pub(crate) onopen: Callback<String>,
    pub(crate) onchoose: Callback<ExplorerSearchChoice>,
    pub(crate) onsearch: Callback<String>,
    /// The host is docked narrow: the path and the finder wrap onto lines.
    #[prop_or_default]
    pub(crate) narrow: bool,
    /// The bar stands flush against its host's edges.
    #[prop_or_default]
    pub(crate) flush: bool,
    /// The kind of drag the host's rows start, which the path takes; a host
    /// that only browses carries nothing.
    #[prop_or_default]
    pub(crate) carries: Option<&'static str>,
    #[prop_or_default]
    pub(crate) onfile: Callback<(String, String)>,
    #[prop_or_default]
    pub(crate) onimport: Option<Callback<(Vec<web_sys::File>, String)>>,
    /// What the search says it finds, where the host holds only folders.
    #[prop_or_default]
    pub(crate) search_label: Option<AttrValue>,
}

/// An item that can be found from either filesystem explorer.  The host owns
/// its identity; this shared view only filters it and returns that identity.
#[derive(Clone, PartialEq)]
pub(crate) struct ExplorerSearchContent {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) search: String,
    pub(crate) folder: String,
}

#[derive(Clone, PartialEq)]
pub(crate) enum ExplorerSearchChoice {
    Folder(String),
    Content(String),
}

/// A filesystem-style path, parent affordance, and file finder shared by the
/// Library, Projects and the folder picker.
#[function_component]
pub(crate) fn ExplorerNav(props: &ExplorerNavProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let matches_open = use_state(|| true);
    let path_ref = use_node_ref();
    let test = &props.test;
    let search_label = props
        .search_label
        .clone()
        .unwrap_or_else(|| l10n.text("folder-search").into());

    {
        let path_ref = path_ref.clone();
        use_effect_with(props.folder.clone(), move |_| {
            if let Some(path) = path_ref.cast::<web_sys::Element>() {
                path.set_scroll_left(path.scroll_width());
            }
        });
    }

    let mut path = vec![(String::new(), AttrValue::from("/"))];
    let mut built = String::new();
    for part in props.folder.split('/').filter(|part| !part.is_empty()) {
        if !built.is_empty() {
            built.push('/');
        }
        built.push_str(part);
        path.push((built.clone(), AttrValue::from(part.to_owned())));
    }
    let parent = props
        .folder
        .rsplit_once('/')
        .map_or(String::new(), |(parent, _)| parent.to_owned());
    let needle = props.search.to_lowercase();
    let folders = props
        .folders
        .iter()
        .filter(|folder| folder.to_lowercase().contains(&needle))
        .cloned()
        .collect::<Vec<_>>();
    let contents = props
        .contents
        .iter()
        .filter(|content| content.search.to_lowercase().contains(&needle))
        .cloned()
        .collect::<Vec<_>>();
    let empty = folders.is_empty() && contents.is_empty();
    html! {
        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::EXPLORER_NAV, props.narrow.then_some(class::NARROW), props.flush.then_some(class::FLUSH))} data-test={format!("{test}-explorer")}>
            <sockel::Button icon={html! { <icon name="arrow-left" /> }} testid={format!("{test}-parent")} disabled={props.folder.is_empty()} title={l10n.text("folder-parent")} label={l10n.text("folder-parent")} onclick={{ let onopen = props.onopen.clone(); Callback::from(move |_| onopen.emit(parent.clone())) }} />
            <nav ref={path_ref} class={class::EXPLORER_PATH} aria-label={l10n.text("folder-path")} data-test={format!("{test}-path")}>
                {for path.into_iter().map(|(folder, label)| html! { <ExplorerPathPart key={folder.clone()} test={test.clone()} folder={folder.clone()} {label} carries={props.carries} onfile={props.onfile.clone()} onimport={props.onimport.clone()} onopen={props.onopen.clone()} /> })}
            </nav>
            <span class={classes!(class::JOINED, class::EXPLORER_SEARCH, props.narrow.then_some(class::NARROW))}>
                <input class={classes!(class::INPUT_TEXT, class::FILL)} data-test={format!("{test}-folder-search")} type="search" placeholder={search_label.clone()} aria-label={search_label.clone()} value={props.search.clone()} onclick={{ let matches_open = matches_open.clone(); Callback::from(move |_| matches_open.set(true)) }} onfocus={{ let matches_open = matches_open.clone(); Callback::from(move |_| matches_open.set(true)) }} oninput={{ let onsearch = props.onsearch.clone(); let matches_open = matches_open.clone(); Callback::from(move |event: InputEvent| { matches_open.set(true); onsearch.emit(event.target_unchecked_into::<web_sys::HtmlInputElement>().value()); }) }} onkeydown={{ let onsearch = props.onsearch.clone(); Callback::from(move |event: KeyboardEvent| if event.key() == "Escape" { event.prevent_default(); event.stop_propagation(); onsearch.emit(String::new()); }) }} />
                <sockel::Button class={classes!(props.search.is_empty().then_some(class::DISABLED))} icon={html! { <icon name="backspace" /> }} testid={format!("{test}-folder-search-clear")} disabled={props.search.is_empty()} title={l10n.text("folder-search-clear")} label={l10n.text("folder-search-clear")} onclick={{ let onsearch = props.onsearch.clone(); Callback::from(move |_| onsearch.emit(String::new())) }} />
            </span>
            if !props.search.is_empty() && *matches_open {
                <div class={class::EXPLORER_MATCHES} data-test={format!("{test}-folder-matches")}>
                    {for folders.into_iter().map(|folder| { let choice = folder.clone(); html! { <button type="button" class={classes!(sockel::class::BUTTON, class::EXPLORER_MATCH)} data-test={format!("{test}-folder-match")} onclick={{ let onchoose = props.onchoose.clone(); let matches_open = matches_open.clone(); Callback::from(move |_| { matches_open.set(false); onchoose.emit(ExplorerSearchChoice::Folder(choice.clone())); }) }}><span class={class::EXPLORER_MATCH_NAME}>{folder}</span></button> } })}
                    {for contents.into_iter().map(|content| { let id = content.id.clone(); let folder = if content.folder.is_empty() { "/".to_owned() } else { content.folder.clone() }; html! { <button type="button" class={classes!(sockel::class::BUTTON, class::EXPLORER_MATCH)} data-test={format!("{test}-content-match")} onclick={{ let onchoose = props.onchoose.clone(); let matches_open = matches_open.clone(); Callback::from(move |_| { matches_open.set(false); onchoose.emit(ExplorerSearchChoice::Content(id.clone())); }) }}><span class={class::EXPLORER_MATCH_NAME}>{content.name}</span><span class={class::EXPLORER_MATCH_PATH}>{folder}</span></button> } })}
                    if empty {
                        <p class={class::EXPLORER_SEARCH_EMPTY} data-test={format!("{test}-search-empty")}>{l10n.text("folder-search-empty")}</p>
                    }
                </div>
            }
        </div>
    }
}

/// Whether `name` can be given to a folder: not blank, not the name it
/// already has, and not the name of another folder.
pub(crate) fn valid_folder_name(name: &str, previous: Option<&str>, folders: &[String]) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.split('/').all(|part| !part.trim().is_empty())
        && previous != Some(name)
        && !folders.iter().any(|folder| folder == name)
}

/// **What a folder is called on its own heading**: the last part of its
/// stored name, since a folder is stored as the whole path down to it and
/// the parts before the last are the folders it is already drawn inside.
pub(crate) fn folder_leaf(folder: &str) -> &str {
    folder.rsplit_once('/').map_or(folder, |(_, name)| name)
}

pub(crate) fn parent_folder(folder: &str) -> &str {
    folder.rsplit_once('/').map_or("", |(parent, _)| parent)
}

/// Where the hand goes when the folder on screen changes from `from` to
/// `to`: back onto the folder just left, the one inside `to` on the way
/// down to `from`, when going up, and inside otherwise.
pub(crate) fn landing(from: &str, to: &str) -> Option<Landing> {
    if from == to {
        return None;
    }

    let rest = if to.is_empty() {
        Some(from)
    } else {
        from.strip_prefix(to)
            .and_then(|rest| rest.strip_prefix('/'))
    };

    let Some(rest) = rest else {
        return Some(Landing::Inside);
    };

    let leaf = rest.split('/').next().unwrap_or(rest);

    Some(Landing::Back(if to.is_empty() {
        leaf.to_owned()
    } else {
        format!("{to}/{leaf}")
    }))
}

pub(crate) fn nearest_folder(folder: &str, folders: &[String]) -> String {
    let mut folder = folder.trim_end_matches('/');
    loop {
        if folder.is_empty() || folders.iter().any(|known| known == folder) {
            return folder.to_owned();
        }
        folder = parent_folder(folder);
    }
}

/// Keep paths with missing intermediate folders reachable from their nearest parent.
pub(crate) fn explorer_children<'a>(folder: &str, folders: &'a [String]) -> Vec<&'a String> {
    folders
        .iter()
        .filter(|child| nearest_folder(parent_folder(child), folders) == folder)
        .collect()
}

pub(crate) fn explorer_child_label<'a>(folder: &str, child: &'a str) -> &'a str {
    child
        .strip_prefix(folder)
        .unwrap_or(child)
        .trim_start_matches('/')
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

/// **Which items are selected**, the way a file manager keeps it: a click
/// picks one, Ctrl or Cmd with it adds or takes one away, and Shift with a
/// click or an arrow picks the run from where the last pick was made. What is
/// carried, moved or deleted is the whole selection when the item acted on
/// is in it, and that item alone when it is not.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Selection<T> {
    picked: Vec<T>,
    anchor: Option<T>,
}

impl<T> Default for Selection<T> {
    fn default() -> Self {
        Self {
            picked: Vec::new(),
            anchor: None,
        }
    }
}

impl<T: Copy + PartialEq> Selection<T> {
    pub(crate) fn contains(&self, item: T) -> bool {
        self.picked.contains(&item)
    }

    pub(crate) fn mark(&self, item: T) -> Html {
        self.mark_among(item, 0)
    }

    /// The mark, where `others` more items are picked elsewhere than here.
    pub(crate) fn mark_among(&self, item: T, others: usize) -> Html {
        if self.picked.len() + others < 2 {
            return Html::default();
        }

        let selected = self.contains(item);
        html! {
            <span class={classes!(class::SELECTION_MARK, selected.then_some(class::CHECKED))} aria-hidden="true">
                if selected { <icon name="check" /> }
            </span>
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.picked.is_empty()
    }

    /// Pick `item` alone.
    pub(crate) fn only(&mut self, item: T) {
        self.picked = vec![item];
        self.anchor = Some(item);
    }

    /// Add `item`, or take it away if it is already picked.
    pub(crate) fn toggle(&mut self, item: T) {
        if let Some(at) = self.picked.iter().position(|picked| *picked == item) {
            self.picked.remove(at);
        } else {
            self.picked.push(item);
        }

        self.anchor = Some(item);
    }

    /// Pick every item from the last one picked to `item`, in the order they
    /// are shown, in place of what was picked.
    pub(crate) fn extend(&mut self, item: T, shown: &[T]) {
        let Some(from) = self
            .anchor
            .and_then(|anchor| shown.iter().position(|s| *s == anchor))
        else {
            self.only(item);
            return;
        };

        let Some(to) = shown.iter().position(|s| *s == item) else {
            return;
        };

        let (low, high) = (from.min(to), from.max(to));
        self.picked = shown[low..=high].to_vec();
    }

    /// A press on `item`, with what was held while pressing.
    pub(crate) fn press(&mut self, item: T, toggle: bool, extend: bool, shown: &[T]) {
        if extend {
            self.extend(item, shown);
        } else if toggle {
            self.toggle(item);
        } else {
            self.only(item);
        }
    }

    pub(crate) fn all(&mut self, shown: &[T]) {
        self.picked = shown.to_vec();
        self.anchor = shown.first().copied();
    }

    pub(crate) fn clear(&mut self) {
        self.picked.clear();
        self.anchor = None;
    }

    pub(crate) fn replace(&mut self, picked: Vec<T>) {
        self.anchor = picked.first().copied();
        self.picked = picked;
    }

    pub(crate) fn picked(&self) -> &[T] {
        &self.picked
    }

    /// Forget whatever is no longer there.
    pub(crate) fn retain(&mut self, keep: impl Fn(T) -> bool) {
        self.picked.retain(|item| keep(*item));

        if self.anchor.is_some_and(|anchor| !keep(anchor)) {
            self.anchor = None;
        }
    }

    /// What acting on `item` acts on: the whole selection when `item` is in
    /// it, in the order it was picked, and `item` alone when it is not.
    pub(crate) fn acting_on(&self, item: T) -> Vec<T> {
        if self.contains(item) {
            self.picked.clone()
        } else {
            vec![item]
        }
    }
}

/// Several carried items written down as one drag: their ids, comma
/// separated.
pub(crate) fn carried<T: std::fmt::Display>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Read back what [`carried`] wrote, leaving out anything unreadable.
pub(crate) fn uncarried<T: std::str::FromStr>(carried: &str) -> Vec<T> {
    carried
        .split(',')
        .filter_map(|item| item.trim().parse().ok())
        .collect()
}

#[derive(Properties, PartialEq)]
pub(crate) struct FolderProps {
    /// The folder on screen itself: its heading is not drawn, only what it
    /// holds.
    #[prop_or_default]
    pub(crate) bare: bool,
    /// The host's prefix for every handle the suite takes hold of.
    pub(crate) test: AttrValue,
    /// The folder's name, empty for the unfiled one.
    pub(crate) folder: AttrValue,
    /// What the folder is called on screen, which for the unfiled one is not
    /// its name.
    pub(crate) label: AttrValue,
    /// How many items the folder holds, where the host counts them.
    #[prop_or_default]
    pub(crate) count: Option<usize>,
    /// Whether what the folder holds is still being read or changed, which
    /// turns a glyph where its count stands.
    #[prop_or_default]
    pub(crate) busy: bool,
    pub(crate) expanded: bool,
    pub(crate) selected: bool,
    /// Whether the folder is picked along with other items, for removing
    /// them together; only a host that selects folders gives `onpick`.
    #[prop_or_default]
    pub(crate) picked: bool,
    /// Whether the pick is drawn: when more than one item is picked.
    #[prop_or_default]
    pub(crate) marked: bool,
    #[prop_or_default]
    pub(crate) onpick: Option<Callback<()>>,
    pub(crate) ontoggle: Callback<()>,
    pub(crate) onparent: Callback<()>,
    /// Where the folder's menu was asked for. The unfiled folder has none,
    /// and neither does a folder in a host without menus.
    #[prop_or_default]
    pub(crate) onmenu: Option<Callback<(f64, f64)>>,
    /// The kind of drag the host's rows start, the only kind this folder
    /// takes; none where the host carries nothing.
    #[prop_or_default]
    pub(crate) carries: Option<&'static str>,
    /// What was carried onto the folder, as the row that started the drag
    /// wrote it.
    #[prop_or_default]
    pub(crate) onfile: Callback<String>,
    /// The kind of drag the host's folders start, which this folder takes
    /// to move them into it.
    #[prop_or_default]
    pub(crate) moves: Option<&'static str>,
    #[prop_or_default]
    pub(crate) onmove: Callback<String>,
    /// Starts carrying the folder, where the host moves folders.
    #[prop_or_default]
    pub(crate) ondrag: Option<Callback<DragEvent>>,
    /// The folder's name being edited in its place, standing where the
    /// heading's name and menu are.
    #[prop_or_default]
    pub(crate) renaming: Option<Html>,
    /// Make a folder inside this one, where the host keeps folders on the
    /// disk and so can nest them.
    #[prop_or_default]
    pub(crate) onadd: Option<Callback<()>>,
    #[prop_or_default]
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

struct FolderDrop {
    over: bool,
    section: NodeRef,
    ondragover: Callback<DragEvent>,
    ondragleave: Callback<DragEvent>,
    ondrop: Callback<DragEvent>,
}

#[hook]
fn use_folder_drop(
    kind: Option<&'static str>,
    moves: Option<&'static str>,
    onmove: Callback<String>,
    onfile: Callback<String>,
    onimport: Option<Callback<Vec<web_sys::File>>>,
) -> FolderDrop {
    let over = use_state_eq(|| false);
    let section = use_node_ref();

    let ondragover = {
        let over = over.clone();
        let accepts_files = onimport.is_some();
        Callback::from(move |event: DragEvent| {
            let external = accepts_files && carries(&event, "Files");
            if kind.is_some_and(|kind| carries(&event, kind))
                || moves.is_some_and(|kind| carries(&event, kind))
                || external
            {
                event.prevent_default();
                event.stop_propagation();

                if let Some(data) = event.data_transfer() {
                    data.set_drop_effect(if external { "copy" } else { "move" });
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
        let onfile = onfile.clone();
        Callback::from(move |event: DragEvent| {
            over.set(false);

            if carries(&event, "Files")
                && let Some(onimport) = &onimport
            {
                event.prevent_default();
                event.stop_propagation();
                if let Some(files) = event.data_transfer().and_then(|data| data.files()) {
                    onimport.emit(
                        (0..files.length())
                            .filter_map(|index| files.get(index))
                            .collect(),
                    );
                }
                return;
            }

            if let Some(kind) = moves.filter(|kind| carries(&event, kind)) {
                event.prevent_default();
                event.stop_propagation();

                if let Some(carried) = event
                    .data_transfer()
                    .and_then(|data| data.get_data(kind).ok())
                {
                    onmove.emit(carried);
                }
            }

            let Some(kind) = kind.filter(|kind| carries(&event, kind)) else {
                return;
            };

            event.prevent_default();
            event.stop_propagation();

            if let Some(carried) = event
                .data_transfer()
                .and_then(|data| data.get_data(kind).ok())
            {
                onfile.emit(carried);
            }
        })
    };

    FolderDrop {
        over: *over,
        section,
        ondragover,
        ondragleave,
        ondrop,
    }
}

#[derive(Properties, PartialEq)]
struct ExplorerPathPartProps {
    test: AttrValue,
    folder: String,
    label: AttrValue,
    carries: Option<&'static str>,
    onfile: Callback<(String, String)>,
    onimport: Option<Callback<(Vec<web_sys::File>, String)>>,
    onopen: Callback<String>,
}

#[function_component]
fn ExplorerPathPart(props: &ExplorerPathPartProps) -> Html {
    let onfile = {
        let onfile = props.onfile.clone();
        let folder = props.folder.clone();
        Callback::from(move |carried| onfile.emit((carried, folder.clone())))
    };
    let FolderDrop {
        over,
        section,
        ondragover,
        ondragleave,
        ondrop,
    } = use_folder_drop(
        props.carries,
        None,
        Callback::noop(),
        onfile,
        props.onimport.clone().map(|onimport| {
            let folder = props.folder.clone();
            Callback::from(move |files| onimport.emit((files, folder.clone())))
        }),
    );
    let onclick = {
        let onopen = props.onopen.clone();
        let folder = props.folder.clone();
        Callback::from(move |_| onopen.emit(folder.clone()))
    };
    html! {
        <button ref={section} type="button" class={classes!(sockel::class::BUTTON, class::BAR_SIZE, class::EXPLORER_PATH_PART, over.then_some(class::DROP_TARGET))} data-test={format!("{}-path-part", props.test)} data-path={props.folder.clone()} {onclick} {ondragover} {ondragleave} {ondrop}>{props.label.clone()}</button>
    }
}

/// **One folder**: a heading that opens and closes it, a menu for renaming
/// and removing it, and what is filed in it underneath. The whole of it takes
/// a row carried onto it, open or closed, and says so while one is over it.
#[function_component]
pub(crate) fn Folder(props: &FolderProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let test = &props.test;
    let unfiled = props.folder.is_empty();
    let FolderDrop {
        over,
        section,
        ondragover,
        ondragleave,
        ondrop,
    } = use_folder_drop(
        props.carries,
        props.moves,
        props.onmove.clone(),
        props.onfile.clone(),
        None,
    );

    let ontoggle = {
        let ontoggle = props.ontoggle.clone();
        let onpick = props.onpick.clone();
        Callback::from(move |event: MouseEvent| {
            let on_mark = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|target| {
                    target
                        .closest(".livemix-selection-mark")
                        .ok()
                        .flatten()
                        .is_some()
                });

            match &onpick {
                Some(onpick) if on_mark || event.ctrl_key() || event.meta_key() => onpick.emit(()),
                _ => ontoggle.emit(()),
            }
        })
    };

    let onkeyup = props.onpick.clone().map(|_| {
        Callback::from(move |event: KeyboardEvent| {
            if event.key() == " " {
                event.prevent_default();
            }
        })
    });

    let onkeydown = {
        let ontoggle = props.ontoggle.clone();
        let onparent = props.onparent.clone();
        let onpick = props.onpick.clone();
        let expanded = props.expanded;
        Callback::from(move |event: KeyboardEvent| {
            let key = event.key();

            if let (" ", Some(onpick)) = (key.as_str(), &onpick) {
                event.prevent_default();
                onpick.emit(());
            } else if key == "ArrowLeft" {
                event.prevent_default();
                onparent.emit(());
            } else if key == "ArrowRight" && !expanded {
                event.prevent_default();
                ontoggle.emit(());
            } else if walk_rows(&event) {
                event.prevent_default();
            }
        })
    };

    let oncontextmenu = props.onmenu.clone().filter(|_| !unfiled).map(|onmenu| {
        Callback::from(move |event: MouseEvent| {
            event.prevent_default();
            onmenu.emit((event.client_x() as f64, event.client_y() as f64))
        })
    });

    let onadd = props.onadd.clone().map(|onadd| {
        Callback::from(move |event: MouseEvent| {
            event.stop_propagation();
            onadd.emit(());
        })
    });

    let select = if unfiled {
        format!("{test}-select-unfiled")
    } else {
        format!("{test}-select-folder")
    };

    html! {
        <section ref={section} class={classes!(class::FOLDER, props.bare.then_some(class::BARE), props.selected.then_some(class::SELECTED), props.picked.then_some(class::PICKED), over.then_some(class::DROP_TARGET))} aria-busy={props.busy.then_some("true")} data-test={format!("{test}-folder-item")} data-folder={props.folder.clone()} {ondragover} {ondragleave} {ondrop}>
            <div class={classes!(ClusterProps { gap: Gap::None, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::FOLDER_HEADING)} {oncontextmenu}>
                if let Some(editor) = props.renaming.clone() {
                    <icon name="folder" class={class::FOLDER_GLYPH} aria-hidden="true" />
                    {editor}
                } else {
                <button type="button" class={class::FOLDER_TOGGLE} data-row="" data-test={select} draggable={props.ondrag.is_some().then_some("true")} ondragstart={props.ondrag.clone()} {onkeydown} {onkeyup} aria-expanded={props.expanded.to_string()} onclick={ontoggle}>
                    if props.marked && !unfiled {
                        <span class={classes!(class::SELECTION_MARK, props.picked.then_some(class::CHECKED))} data-test={format!("{test}-folder-mark")} aria-hidden="true">
                            if props.picked { <icon name="check" /> }
                        </span>
                    }
                    <icon name={if props.expanded { "folder-open" } else { "folder" }} aria-hidden="true" />
                    <span class={class::FOLDER_LABEL}>{props.label.clone()}</span>
                    if props.busy {
                        <icon name="arrow-path" class={classes!(class::FOLDER_BUSY, class::LIBRARY_SPINNER)} data-test={format!("{test}-folder-busy")} title={l10n.text("folder-busy")} />
                    } else if let Some(count) = props.count {
                        <span class={class::FOLDER_COUNT}>{count}</span>
                    }
                </button>
                <span class={class::SEGMENTED}>
                    if let Some(onadd) = onadd {
                        <sockel::Button class={classes!(class::ROW_PRESS, class::FOLDER_ADD)} variant={sockel::ButtonVariant::Quiet} icon={html! { <icon name="folder-plus" /> }} testid={format!("{test}-folder-add")} label={l10n.text("folder-add")} title={l10n.text("folder-add")} onclick={onadd} />
                    }
                </span>
                }
            </div>
            if props.expanded {
                <div class={class::FOLDER_ITEMS}>
                    {props.children.clone()}
                    if props.count.unwrap_or(0) == 0 && props.children.is_empty() {
                        <p class={class::FOLDER_EMPTY}>{l10n.text("folder-empty")}</p>
                    }
                </div>
            }
        </section>
    }
}

/// **Move to another folder, from an item's own menu**: the keyboard's way
/// of doing what carrying the item onto a folder does. One row per folder it
/// is not already in, the top folder included, and nothing at all when there
/// is nowhere else to go.
pub(crate) fn move_to_rows(
    l10n: &Phrases,
    test: &'static str,
    current: &str,
    folders: &[String],
    top: AttrValue,
    onmove: Callback<String>,
) -> Html {
    let mut destinations = vec![(String::new(), top)];
    destinations.extend(
        folders
            .iter()
            .map(|folder| (folder.clone(), AttrValue::from(folder.clone()))),
    );
    destinations.retain(|(folder, _)| folder != current);

    if destinations.is_empty() {
        return Html::default();
    }

    html! {
        <>
            <separator />
            <menu-group>
                {for destinations.into_iter().map(|(folder, label)| {
                    let onmove = onmove.clone();
                    let choice = AttrValue::from(folder.clone());
                    html! {
                        <sockel::MenuItem
                            testid={AttrValue::from(test)}
                            onclick={Callback::from(move |_: MouseEvent| onmove.emit(folder.clone()))}
                            data={vec![("data-choice", choice)]}
                            icon={html! { <icon name="folder-arrow-down" class={class::MENU_GLYPH} aria-hidden="true" /> }}
                        >
                            {l10n.msg("folder-move-to", &args([("folder", label.to_string())]))}
                        </sockel::MenuItem>
                    }
                })}
            </menu-group>
        </>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct FolderMenuProps {
    pub(crate) test: AttrValue,
    pub(crate) folder: AttrValue,
    pub(crate) at: (f64, f64),
    /// Whether nothing is filed in the folder, which without `remove_cost` is
    /// the only way it can be removed.
    pub(crate) empty: bool,
    /// What removing the folder takes with it, as the host words it. With it
    /// the folder can be removed whatever it holds.
    #[prop_or_default]
    pub(crate) remove_cost: Option<AttrValue>,
    /// What deleting the folder and its audio from the disk costs, and the
    /// press that does it; none where there is nothing to delete.
    #[prop_or_default]
    pub(crate) delete: Option<(AttrValue, Callback<()>)>,
    pub(crate) onrename: Callback<()>,
    pub(crate) onremove: Callback<()>,
    pub(crate) onclose: Callback<()>,
}

#[derive(Clone, Copy, PartialEq)]
enum Confirming {
    Remove,
    Delete,
}

/// **What can be done to one folder.** Where the host says what removing it
/// takes with it, it can be removed whatever it holds, and its audio deleted
/// from the disk; otherwise only an empty folder can be removed, so removing
/// one never moves or loses what is filed. Either way it asks first, saying
/// exactly what goes.
#[function_component]
pub(crate) fn FolderMenu(props: &FolderMenuProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let test = &props.test;
    let confirming = use_state(|| None::<Confirming>);
    let remove_anchor = use_node_ref();
    let delete_anchor = use_node_ref();

    let onrename = {
        let onrename = props.onrename.clone();
        Callback::from(move |_: MouseEvent| onrename.emit(()))
    };

    let arm = |what: Confirming| {
        let confirming = confirming.clone();
        Callback::from(move |_: MouseEvent| confirming.set(Some(what)))
    };

    let oncancel = {
        let confirming = confirming.clone();
        Callback::from(move |()| confirming.set(None))
    };

    let removable = props.empty || props.remove_cost.is_some();

    let remove_hint = if props.remove_cost.is_some() {
        l10n.text("folder-remove-all-hint")
    } else if props.empty {
        l10n.text("folder-remove-hint")
    } else {
        l10n.text("folder-remove-not-empty")
    };

    let remove_cost = props
        .remove_cost
        .clone()
        .unwrap_or_else(|| l10n.text("folder-remove-cost").into());

    let folder = || args([("folder", props.folder.to_string())]);

    html! {
        <>
            <ContextMenu icon="folder" restore_focus=true at={Some(props.at)} on_close={props.onclose.clone()} prompt={props.folder.clone()}>
                <sockel::MenuItem
                    testid={AttrValue::from(format!("{test}-rename-folder"))}
                    title={l10n.text("folder-rename-hint")}
                    onclick={onrename}
                    icon={html! { <icon name="pencil" class={class::MENU_GLYPH} aria-hidden="true" /> }}
                >
                    {l10n.text("folder-rename")}
                </sockel::MenuItem>
                <sockel::MenuItem
                    node_ref={remove_anchor.clone()}
                    danger=true
                    haspopup="menu"
                    disabled={!removable}
                    testid={AttrValue::from(format!("{test}-remove-folder"))}
                    title={remove_hint}
                    onclick={arm(Confirming::Remove)}
                    icon={html! { <icon name="folder-minus" class={classes!(class::MENU_GLYPH, class::DANGER)} aria-hidden="true" /> }}
                >
                    {l10n.text("folder-remove")}
                </sockel::MenuItem>
                if props.delete.is_some() {
                    <sockel::MenuItem
                        node_ref={delete_anchor.clone()}
                        danger=true
                        haspopup="menu"
                        testid={AttrValue::from(format!("{test}-delete-folder"))}
                        title={l10n.text("folder-delete-hint")}
                        onclick={arm(Confirming::Delete)}
                        icon={html! { <icon name="x-circle" class={classes!(class::MENU_GLYPH, class::DANGER)} aria-hidden="true" /> }}
                    >
                        {l10n.text("folder-delete")}
                    </sockel::MenuItem>
                }
            </ContextMenu>
            if *confirming == Some(Confirming::Remove) && removable {
                <Confirm
                    icon="folder-minus"
                    prompt={l10n.msg("folder-remove-prompt", &folder())}
                    cost={remove_cost}
                    action={l10n.text("folder-remove")}
                    anchor={remove_anchor}
                    onconfirm={props.onremove.clone()}
                    oncancel={oncancel.clone()}
                    test={AttrValue::from(format!("{test}-remove-folder-confirm"))}
                />
            }
            if let (Some(Confirming::Delete), Some((cost, ondelete))) = (*confirming, props.delete.clone()) {
                <Confirm
                    icon="x-circle"
                    prompt={l10n.msg("folder-delete-prompt", &folder())}
                    {cost}
                    action={l10n.text("folder-delete")}
                    anchor={delete_anchor}
                    onconfirm={ondelete}
                    {oncancel}
                    test={AttrValue::from(format!("{test}-delete-folder-confirm"))}
                />
            }
        </>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct FolderEditorProps {
    pub(crate) test: AttrValue,
    /// Whether this renames a folder, in its place, rather than making one
    /// above the list. The suite tells the two apart by the field's handle.
    pub(crate) renaming: bool,
    pub(crate) value: AttrValue,
    pub(crate) valid: bool,
    /// Why the name was refused, in plain words.
    #[prop_or_default]
    pub(crate) problem: Option<AttrValue>,
    /// The field's text whenever it changes, typed or not.
    pub(crate) oninput: Callback<String>,
    pub(crate) onsubmit: Callback<()>,
    pub(crate) oncancel: Callback<()>,
}

/// **The field a folder is named in**, for making one or renaming one. A
/// folder being renamed is renamed where its name is shown; a new one is
/// named in a band above the list, there being no place for it yet.
#[function_component]
pub(crate) fn FolderEditor(props: &FolderEditorProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let test = &props.test;

    let field = if props.renaming {
        format!("{test}-folder-name")
    } else {
        format!("{test}-new-folder")
    };

    let editor = html! {
        <NameEditor
            test={AttrValue::from(format!("{test}-folder-editor"))}
            field={AttrValue::from(field)}
            save={AttrValue::from(format!("{test}-create-folder"))}
            cancel={AttrValue::from(format!("{test}-cancel-folder"))}
            icon={(!props.renaming).then_some(AttrValue::from("folder-plus"))}
            label={l10n.text("folder-name")}
            save_label={l10n.text("folder-save")}
            value={props.value.clone()}
            valid={props.valid}
            problem={props.problem.clone()}
            oninput={props.oninput.clone()}
            onsubmit={props.onsubmit.clone()}
            oncancel={props.oncancel.clone()}
        />
    };

    if props.renaming {
        editor
    } else {
        html! { <div class={class::FOLDER_EDITOR}>{editor}</div> }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_up_lands_on_the_folder_left_and_going_down_lands_inside() {
        assert_eq!(landing("Gigs", "Gigs"), None);
        assert_eq!(landing("", "Gigs"), Some(Landing::Inside));
        assert_eq!(landing("Gigs", "Gigs/Winter"), Some(Landing::Inside));
        assert_eq!(landing("Gigs", "Talks"), Some(Landing::Inside));
        assert_eq!(landing("Gigs", ""), Some(Landing::Back("Gigs".into())));
        assert_eq!(
            landing("Gigs/Winter/Late", ""),
            Some(Landing::Back("Gigs".into()))
        );
        assert_eq!(
            landing("Gigs/Winter/Late", "Gigs"),
            Some(Landing::Back("Gigs/Winter".into()))
        );
        assert_eq!(landing("Gigsy", "Gigs"), Some(Landing::Inside));
    }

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
        assert!(valid_folder_name("Gigs/Winter", None, &folders));
        assert!(!valid_folder_name("Gigs/", None, &folders));
        assert!(!valid_folder_name("Gigs//Winter", None, &folders));
    }

    #[test]
    fn a_selection_picks_toggles_and_extends_like_a_file_manager() {
        let shown = [1, 2, 3, 4, 5];
        let mut selection = Selection::default();

        selection.press(2, false, false, &shown);
        assert_eq!(selection.acting_on(2), [2]);

        selection.press(4, false, true, &shown);
        assert_eq!(selection.acting_on(3), [2, 3, 4]);

        selection.press(3, true, false, &shown);
        assert_eq!(selection.acting_on(2), [2, 4]);
        assert_eq!(selection.acting_on(5), [5]);

        selection.press(5, false, true, &shown);
        assert_eq!(selection.acting_on(5), [3, 4, 5]);

        selection.retain(|item| item != 4);
        assert_eq!(selection.acting_on(3), [3, 5]);

        selection.all(&shown);
        assert_eq!(selection.acting_on(1), shown);

        selection.clear();
        assert!(selection.is_empty());
    }

    #[test]
    fn carried_items_read_back() {
        assert_eq!(carried(&[1, 22, 3]), "1,22,3");
        assert_eq!(uncarried::<u32>("1,22,x,3"), [1, 22, 3]);
    }

    #[test]
    fn folder_names_leave_out_unfiled_and_repeat_nothing() {
        let made = vec!["Later".to_string(), "Gigs".to_string()];
        let names = folder_names(["", "Gigs", "Demos", "Gigs"], &made);
        assert_eq!(names, ["Demos", "Gigs", "Later"]);
    }

    #[test]
    fn explorer_envelopes_reject_unknown_versions_and_malformed_payloads() {
        let mut state = ExplorerState {
            version: EXPLORER_VERSION,
            folder: "Gigs".to_owned(),
            search: "Winter".to_owned(),
            selected: vec!["one".to_owned()],
        };
        let decoded = ExplorerState::decode(&api::value_of(&state).unwrap()).unwrap();
        assert_eq!(decoded.folder, "Gigs");
        assert_eq!(decoded.search, "Winter");
        assert_eq!(decoded.selected, ["one"]);

        state.version += 1;
        assert!(ExplorerState::decode(&api::value_of(&state).unwrap()).is_none());
        assert!(ExplorerState::decode(&api::value_of(&"invalid").unwrap()).is_none());
    }

    #[test]
    fn nested_paths_without_intermediate_rows_remain_reachable() {
        let folders = ["Gigs/Winter", "Tours", "Tours/Summer/Shows"].map(String::from);
        assert_eq!(explorer_children("", &folders), [&folders[0], &folders[1]]);
        assert_eq!(explorer_children("Tours", &folders), [&folders[2]]);
        assert_eq!(explorer_child_label("", &folders[0]), "Gigs/Winter");
        assert_eq!(explorer_child_label("Tours", &folders[2]), "Summer/Shows");
    }

    #[test]
    fn a_missing_explorer_folder_uses_its_nearest_surviving_parent() {
        let folders = vec!["Gigs".to_owned(), "Gigs/Winter".to_owned()];

        assert_eq!(nearest_folder("Gigs/Winter/Shows", &folders), "Gigs/Winter");
        assert_eq!(nearest_folder("Gone/Shows", &folders), "");
    }
}
