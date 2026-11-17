//! **The Library's Removed view**, its trash: every recording removed from the
//! Library, and any an earlier desk moved into the takes folder's `removed`
//! folder. Each can be restored or deleted from the disk for good, one at a
//! time or as a selection, and the whole list emptied; deleting always asks
//! first, since it cannot be undone.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use api::RecordingId;
use plinth::{Align, Gap, Justify, cluster, stack};
use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::library_names::{file_stem, synced_recording_name};
use crate::components::moment::{when, when_short};
use crate::components::settings::size;
use crate::components::{Confirm, Sort, SortHeader, SortLead, SortTrail};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::ui::{ProblemMark, TakeFolder, TakeLocation};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Back to the recordings.
    pub(crate) onback: Callback<()>,
    /// Something was restored or deleted, so the Library is read again.
    pub(crate) onchanged: Callback<()>,
}

/// One Trash entry: a file, and the recording of it when one names it.
type Entry = (String, Option<RecordingId>);

/// What a delete is about to reach.
#[derive(Clone, PartialEq)]
pub(crate) enum Deleting {
    Picked { files: Vec<Entry>, trigger: Entry },
    All,
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Takes(api::RetiredTakesResponse),
    Pick(Entry, bool),
    Restore(Entry),
    ArmDelete(Option<Deleting>),
    Delete,
    Answered(Entry, api::RetiredTakeResponse),
    Emptied,
    /// The desk said a recording changed, which may be one removed or
    /// restored on another client.
    RecordingsChanged,
    /// A burst of those has passed; look once at what is in Trash now.
    CheckTrashed,
    Sort(Sort),
}

pub(crate) struct LibraryRemoved {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    takes: Option<Rc<Vec<api::RetiredTake>>>,
    order: Sort,
    picked: HashSet<Entry>,
    deleting: Option<Deleting>,
    problems: HashMap<Entry, &'static str>,
    anchor: NodeRef,
    row_anchors: HashMap<Entry, NodeRef>,
    _recordings: crate::state::Listener<crate::state::Change<api::TrackId>>,
    /// The recordings the desk last said were in Trash, so only a change to
    /// which ones are reads the list again.
    trashed: BTreeSet<RecordingId>,
    /// A read is on its way, and whether another is wanted once it lands.
    asking: bool,
    again: bool,
    /// Whether a look at what is in Trash is already put off.
    check_armed: bool,
}

impl LibraryRemoved {
    /// Read the list, or ask for it again once the read on its way lands.
    fn ask(&mut self, ctx: &Context<Self>) {
        if self.asking {
            self.again = true;
            return;
        }

        self.asking = true;
        self.global.retired_takes(ctx.link().callback(Msg::Takes));
    }

    fn trashed_now(&self) -> BTreeSet<RecordingId> {
        self.global
            .recordings()
            .borrow()
            .values()
            .filter(|recording| recording.removed)
            .map(|recording| recording.id)
            .collect()
    }

    /// What the Library calls the recording at `file`, or the file's own
    /// name when no recording names it.
    fn shown(&self, (file, id): &Entry) -> String {
        self.global
            .recordings()
            .borrow()
            .values()
            .filter(|recording| match id {
                Some(id) => recording.id == *id,
                None => recording.file == *file,
            })
            .max_by_key(|recording| recording.removed)
            .map_or_else(
                || file_stem(file).to_owned(),
                |recording| synced_recording_name(&self.l10n, recording),
            )
    }

    /// Every removed recording, in the order the reader chose.
    fn ordered<'a>(&self, takes: &'a [api::RetiredTake]) -> Vec<&'a api::RetiredTake> {
        let mut ordered = takes.iter().collect::<Vec<_>>();

        self.order.sort(
            &mut ordered,
            |take| self.shown(&entry(take)),
            |take| take.at,
            |take| if take.missing { 0 } else { take.bytes },
        );

        ordered
    }

    /// The files an action on `file` reaches: every picked one when it is
    /// among them, and that one alone when it is not.
    fn acting_on(&self, entry: &Entry) -> Vec<Entry> {
        match self.picked.contains(entry) {
            true => self.picked.iter().cloned().collect(),
            false => vec![entry.clone()],
        }
    }
}

fn entry(take: &api::RetiredTake) -> Entry {
    (take.file.clone(), take.recording_id)
}

fn refusal_key(refusal: api::ActionRefusal) -> &'static str {
    match refusal {
        api::ActionRefusal::Missing => "retired-error-missing",
        api::ActionRefusal::Busy => "retired-error-busy",
        _ => "retired-error-failed",
    }
}

impl Component for LibraryRemoved {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let _recordings = global.on_tracks(ctx.link().batch_callback(|change| {
            matches!(change, crate::state::Change::All).then_some(Msg::RecordingsChanged)
        }));

        let mut removed = Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            takes: None,
            order: Sort::load("library-removed"),
            picked: HashSet::new(),
            deleting: None,
            problems: HashMap::new(),
            anchor: NodeRef::default(),
            row_anchors: HashMap::new(),
            _recordings,
            trashed: BTreeSet::new(),
            asking: false,
            again: false,
            check_armed: false,
        };

        removed.trashed = removed.trashed_now();
        removed.ask(ctx);
        removed
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::RecordingsChanged => {
                if !self.check_armed {
                    self.check_armed = true;
                    crate::ui::later(50, ctx.link().callback(|()| Msg::CheckTrashed));
                }

                false
            }
            Msg::CheckTrashed => {
                self.check_armed = false;
                let trashed = self.trashed_now();

                if trashed != self.trashed {
                    self.trashed = trashed;
                    self.ask(ctx);
                }

                false
            }
            Msg::Takes(response) => {
                self.asking = false;

                if std::mem::take(&mut self.again) {
                    self.ask(ctx);
                }

                let takes = Rc::new(response.takes);
                self.picked
                    .retain(|key| takes.iter().any(|take| &entry(take) == key));
                self.row_anchors
                    .retain(|key, _| takes.iter().any(|take| &entry(take) == key));
                for take in takes.iter() {
                    self.row_anchors.entry(entry(take)).or_default();
                }
                // A confirmation must never outlive the rows it describes.
                let still_present = match &self.deleting {
                    Some(Deleting::Picked { files, trigger }) => {
                        self.row_anchors.contains_key(trigger)
                            && files.iter().all(|key| self.row_anchors.contains_key(key))
                    }
                    Some(Deleting::All) => !takes.is_empty(),
                    None => true,
                };
                if !still_present {
                    self.deleting = None;
                }
                self.takes = Some(takes);
                true
            }
            Msg::Sort(order) => {
                self.order = order;
                order.store("library-removed");
                true
            }
            Msg::Pick(key, toggle) => {
                if toggle {
                    if !self.picked.remove(&key) {
                        self.picked.insert(key);
                    }
                } else {
                    self.picked.clear();
                    self.picked.insert(key);
                }
                true
            }
            Msg::Restore(key) => {
                for key in self.acting_on(&key) {
                    let global = self.global.clone();
                    let restored = key.clone();

                    let done = ctx
                        .link()
                        .callback(move |response: api::RetiredTakeResponse| {
                            if response.refusal.is_none()
                                && let Some(id) = global
                                    .recordings()
                                    .borrow()
                                    .values()
                                    .find(|recording| match restored.1 {
                                        Some(id) => recording.id == id,
                                        None => recording.file == restored.0,
                                    })
                                    .map(|recording| recording.id)
                            {
                                global.clear_recording_problem(id);
                            }

                            Msg::Answered(restored.clone(), response)
                        });

                    self.global.restore_retired_take(key.0, key.1, done);
                }

                self.picked.clear();
                true
            }
            Msg::ArmDelete(deleting) => {
                self.deleting = deleting;
                true
            }
            Msg::Delete => {
                match self.deleting.take() {
                    Some(Deleting::Picked { files, .. }) => {
                        for key in files {
                            let deleted = key.clone();
                            let done = ctx
                                .link()
                                .callback(move |response| Msg::Answered(deleted.clone(), response));
                            self.global.remove_retired_take(key.0, key.1, done);
                        }
                    }
                    Some(Deleting::All) => {
                        self.global
                            .remove_retired_takes(ctx.link().callback(|_| Msg::Emptied));
                    }
                    None => return false,
                }

                self.picked.clear();
                true
            }
            Msg::Answered(key, response) => {
                match response.refusal {
                    Some(refusal) => {
                        self.problems.insert(key, refusal_key(refusal));
                    }
                    None => {
                        self.problems.remove(&key);
                    }
                }

                ctx.props().onchanged.emit(());
                self.ask(ctx);
                true
            }
            Msg::Emptied => {
                ctx.props().onchanged.emit(());
                self.ask(ctx);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let takes = self.takes.clone().unwrap_or_default();

        let confirm = self.deleting.clone().and_then(|deleting| {
            let anchor = match &deleting {
                Deleting::Picked { trigger, .. } => self.row_anchors.get(trigger)?.clone(),
                Deleting::All => self.anchor.clone(),
            };
            let prompt = match &deleting {
                Deleting::Picked { files, .. } if files.len() == 1 => self.l10n.msg(
                    "retired-remove-prompt",
                    &args([("name", self.shown(&files[0]))]),
                ),
                Deleting::Picked { files, .. } => self.l10n.msg(
                    "library-removed-delete-many-prompt",
                    &args([("count", files.len())]),
                ),
                Deleting::All => self
                    .l10n
                    .msg("retired-remove-all-prompt", &args([("count", takes.len())])),
            };

            Some(html! {
                <Confirm
                    {prompt}
                    cost={self.l10n.text("retired-remove-cost")}
                    action={self.l10n.text(match deleting {
                        Deleting::All => "retired-remove-all-action",
                        Deleting::Picked { .. } => "retired-remove-action",
                    })}
                    {anchor}
                    restore_focus=true
                    onconfirm={link.callback(|()| Msg::Delete)}
                    oncancel={link.callback(|()| Msg::ArmDelete(None))}
                    test="library-removed-confirm"
                />
            })
        });

        let rows = self.ordered(&takes).into_iter().map(|take| {
            let key = entry(take);
            let file = take.file.clone();
            let picked = self.picked.contains(&key);

            let onpick = {
                let key = key.clone();
                link.callback(move |event: MouseEvent| {
                    Msg::Pick(key.clone(), event.ctrl_key() || event.meta_key())
                })
            };

            let restore = {
                let key = key.clone();
                link.callback(move |_: MouseEvent| Msg::Restore(key.clone()))
            };

            let delete = {
                let files = self.acting_on(&key);
                let trigger = key.clone();
                link.callback(move |_: MouseEvent| {
                    Msg::ArmDelete(Some(Deleting::Picked { files: files.clone(), trigger: trigger.clone() }))
                })
            };

            let pass = self.l10n.text(match take.pass {
                api::RetiredPass::Startup => "retired-pass-startup",
                api::RetiredPass::AfterRecording => "retired-pass-after-recording",
                api::RetiredPass::Forgotten => "retired-pass-forgotten",
                api::RetiredPass::LibraryRemoved => "retired-pass-library-removed",
                api::RetiredPass::Converted => "retired-pass-converted",
            });

            let restore_label = self.l10n.text(match take.pass {
                api::RetiredPass::LibraryRemoved | api::RetiredPass::Converted => {
                    "retired-restore-library-action"
                }
                _ => "retired-restore-action",
            });

            html! {
                <div key={format!("{file}#{:?}", take.recording_id)} class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::LIBRARY_REMOVED_ROW, picked.then_some(class::SELECTED))} data-test="library-removed-row" data-file={file.clone()} aria-selected={picked.to_string()}>
                    <button type="button" class={class::LIBRARY_REMOVED_NAME} data-test="library-removed-name" title={take.path.clone()} onclick={onpick}>
                        <span class={class::LIBRARY_RECORDING_NAME}>{self.shown(&key)}</span>
                    </button>
                    if let Some(key) = self.problems.get(&key) {
                        <ProblemMark message={self.l10n.text(key)} test="library-removed-problem" />
                    }
                    <span class={classes!(class::SORT_CELL, class::SORT_CELL_MODIFIED)} data-test="library-removed-at" title={format!("{pass} \u{b7} {}", when(take.at * 1000, self.l10n.text("retired-when-unknown")))}>{when_short(take.at * 1000, &self.l10n)}</span>
                    if take.missing {
                        <span class={classes!(class::SORT_CELL, class::SORT_CELL_SIZE)} data-test="library-removed-missing" title={format!("{}. {}", self.l10n.text("retired-audio-missing"), self.l10n.text("retired-audio-missing-hint"))}>
                            <icon name="exclamation-triangle" class={class::WARNING} />
                        </span>
                    } else {
                        <span class={classes!(class::SORT_CELL, class::SORT_CELL_SIZE)} data-test="library-removed-size">{size(take.bytes)}</span>
                    }
                    <span class={plinth::action_row(true, false)}>
                        <TakeLocation
                            path={AttrValue::from(take.path.clone())}
                            folder={TakeFolder::Retired}
                            copy_test="library-removed-copy-path"
                            reveal_test="library-removed-reveal"
                        />
                        <button type="button" class={classes!(plinth::class::BUTTON, plinth::class::ICON)} data-test="library-removed-restore" title={restore_label.clone()} aria-label={restore_label} onclick={restore}>
                            <icon name="arrow-uturn-left" />
                        </button>
                        <button type="button" tabindex="0" ref={self.row_anchors.get(&key).cloned().unwrap_or_default()} class={classes!(plinth::class::BUTTON, plinth::class::ICON, plinth::class::DANGER)} data-test="library-removed-delete" data-file={file.clone()} title={self.l10n.text("retired-remove-action")} aria-label={self.l10n.text("retired-remove-action")} onclick={delete}>
                            <icon name="x-circle" />
                        </button>
                    </span>
                </div>
            }
        });

        html! {
            <div class={classes!(stack(Gap::Snug), class::LIBRARY_REMOVED)} data-test="library-removed">
                <div class={classes!(class::BROWSE_HEAD, class::TRAILING)}>
                    <button type="button" class={classes!(plinth::class::BUTTON, plinth::class::ICON, plinth::class::QUIET, class::ROW_PRESS)} data-test="library-removed-back" title={self.l10n.text("library-removed-back")} aria-label={self.l10n.text("library-removed-back")} onclick={ctx.props().onback.reform(|_: MouseEvent| ())}>
                        <icon name="arrow-left" />
                    </button>
                    <icon name="trash" class={class::LIBRARY_REMOVED_GLYPH} aria-hidden="true" />
                    <strong class={class::LIBRARY_REMOVED_TITLE}>{self.l10n.text("library-removed")}</strong>
                    <span class={class::FOLDER_COUNT}>{takes.len()}</span>
                    if !takes.is_empty() {
                        <button type="button" tabindex="0" ref={self.anchor.clone()} class={classes!(plinth::class::BUTTON, plinth::class::QUIET, plinth::class::DANGER, class::BAR_ACTION)} data-test="library-removed-empty" onclick={link.callback(|_: MouseEvent| Msg::ArmDelete(Some(Deleting::All)))}>
                            <icon name="x-circle" />
                            <span>{self.l10n.text("library-removed-empty")}</span>
                        </button>
                    }
                </div>
                <p class={class::LIBRARY_REMOVED_HINT}>{self.l10n.text("library-removed-hint")}</p>
                {for confirm}
                if takes.is_empty() {
                    if self.takes.is_some() {
                        <p class={classes!(class::FOLDER_EMPTY, class::COMPACT)} data-test="library-removed-none">{self.l10n.text("retired-none")}</p>
                    }
                } else {
                    <SortHeader
                        test="library-removed"
                        lead={SortLead::Text}
                        trail={SortTrail::Text}
                        sort={self.order}
                        modified={self.l10n.text("retired-column-removed")}
                        size={self.l10n.text("retired-column-size")}
                        onsort={link.callback(Msg::Sort)}
                    />
                    <div class={stack(Gap::None)}>{for rows}</div>
                }
            </div>
        }
    }
}
