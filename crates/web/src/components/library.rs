//! **Every recording the desk holds**, browsed apart from the takes laid on
//! the timeline: several takes can share one recording after a split, so the
//! timeline's own list is never the complete one.
//!
//! Fetched once, on open, rather than kept live: nothing here needs to notice
//! a recording another browser is renaming while this window is open, and a
//! plain request keeps this window out of the reactive event path every other
//! one of them rides.

use std::rc::Rc;

use api::RecordingId;
use wasm_bindgen::JsValue;
use yew::prelude::*;

use crate::Global;
use crate::components::{Choice, EntityTable, Format, MidiFormat, Select, TextInput};
use crate::ctx::link_ctx;
use crate::l10n::L10n;
use crate::ui::{TakeFolder, TakeLocation};

pub(crate) enum Msg {
    SetL10n(L10n),
    Recordings(Rc<Vec<api::LibraryRecording>>),
    SetName(RecordingId, String),
    SetFolder(RecordingId, String),
    SetFilter(String),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct Library {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    recordings: Rc<Vec<api::LibraryRecording>>,
    filter: String,
}

impl Library {
    fn ask(&self, ctx: &Context<Self>) {
        let on_recordings = ctx
            .link()
            .callback(|response: api::LibraryRecordingsResponse| {
                Msg::Recordings(Rc::new(response.recordings))
            });

        self.global.library_recordings(on_recordings);
    }

    /// Change one field of one recording in the list already on hand, so the
    /// row reflects an edit at once rather than waiting on a fresh fetch.
    fn edit(&mut self, id: RecordingId, apply: impl FnOnce(&mut api::LibraryRecording)) {
        let Some(recordings) = Rc::get_mut(&mut self.recordings) else {
            let mut recordings = (*self.recordings).clone();

            if let Some(recording) = recordings.iter_mut().find(|r| r.recording_id == id) {
                apply(recording);
            }

            self.recordings = Rc::new(recordings);
            return;
        };

        if let Some(recording) = recordings.iter_mut().find(|r| r.recording_id == id) {
            apply(recording);
        }
    }

    /// Where a recording's file is, as a path somebody can paste elsewhere.
    fn path(&self, file: &str) -> String {
        let directory = self.global.transport().borrow().directory.clone();

        if directory.is_empty() {
            return file.to_string();
        }

        format!("{}/{}", directory.trim_end_matches('/'), file)
    }

    /// Every folder a recording is filed under, for the filter offered above
    /// the table.
    fn folders(&self) -> Vec<String> {
        let mut folders = self
            .recordings
            .iter()
            .map(|r| r.folder.clone())
            .filter(|folder| !folder.is_empty())
            .collect::<Vec<_>>();

        folders.sort_unstable();
        folders.dedup();
        folders
    }

    /// The track names using one recording, for the reader who wants to know
    /// where it still plays. A track with no name of its own still counts --
    /// naming it is a separate decision from whether it plays this recording.
    fn uses(&self, uses: &[api::LibraryUse]) -> String {
        let tracks = self.global.tracks().borrow();
        let untitled = self.l10n.text("library-untitled-track");

        let mut names = uses
            .iter()
            .filter_map(|u| tracks.get(&u.track_id))
            .map(|t| {
                if t.name.is_empty() {
                    untitled.to_string()
                } else {
                    t.name.clone()
                }
            })
            .collect::<Vec<_>>();

        names.sort_unstable();
        names.dedup();
        names.join(", ")
    }

    fn row(&self, ctx: &Context<Self>, recording: &api::LibraryRecording) -> Html {
        let link = ctx.link();
        let id = recording.recording_id;
        let uses = self.uses(&recording.uses);

        let onname = link.callback(move |name| Msg::SetName(id, name));
        let onfolder = link.callback(move |folder| Msg::SetFolder(id, folder));

        let format = if recording.signal.is_midi() {
            html! { <MidiFormat rate={recording.rate} test="library-format" /> }
        } else {
            html! {
                <Format
                    rate={recording.rate}
                    channels={recording.channels}
                    format={recording.format}
                    test="library-format"
                />
            }
        };

        html! {
            <div class="entity-row" data-test="library-row" key={id.to_string()}>
                <span class="entity-name">
                    <TextInput
                        value={recording.name.clone()}
                        test="library-name"
                        title={self.l10n.text("library-name")}
                        placeholder={AttrValue::from(recording.file.clone())}
                        onchange={onname}
                    />
                </span>

                <span class="entity-cell" data-test="library-length">
                    {crate::components::timecode(
                        recording.frames as f64 / f64::from(recording.rate.max(1)),
                    )}
                </span>

                <span class="entity-cell">{format}</span>

                <span class="entity-cell" data-test="library-when">
                    {when(recording.started, &self.l10n)}
                </span>

                <span class="entity-cell">
                    <TextInput
                        value={recording.folder.clone()}
                        test="library-folder"
                        title={self.l10n.text("library-folder")}
                        placeholder={self.l10n.text("library-unfiled")}
                        onchange={onfolder}
                    />
                </span>

                <span class="entity-cell" data-test="library-uses">
                    if recording.uses.is_empty() {
                        {self.l10n.text("library-unused")}
                    } else {
                        {uses}
                    }
                </span>

                <span class="actions entity-actions">
                    <TakeLocation
                        path={self.path(&recording.file)}
                        folder={TakeFolder::Recording(id)}
                        button_class={classes!("entity-action")}
                        copy_test="library-copy-path"
                        reveal_test="library-reveal"
                    />
                </span>
            </div>
        }
    }
}

impl Component for Library {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let library = Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            recordings: Rc::new(Vec::new()),
            filter: String::new(),
        };

        library.ask(ctx);
        library
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Recordings(recordings) => {
                self.recordings = recordings;
                true
            }
            Msg::SetName(id, name) => {
                self.global.rename_recording(id, name.clone());
                self.edit(id, |r| r.name = name);
                true
            }
            Msg::SetFolder(id, folder) => {
                self.global.set_recording_folder(id, folder.clone());
                self.edit(id, |r| r.folder = folder);
                true
            }
            Msg::SetFilter(filter) => {
                self.filter = filter;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let shown = self
            .recordings
            .iter()
            .filter(|r| self.filter.is_empty() || r.folder == self.filter)
            .collect::<Vec<_>>();

        let onfilter = link.callback(Msg::SetFilter);

        let mut options = vec![Choice::new(
            String::new(),
            self.l10n.text("library-all-folders"),
        )];
        options.extend(
            self.folders()
                .into_iter()
                .map(|folder| Choice::new(folder.clone(), folder)),
        );

        html! {
            <column class="library-page">
                <row class="library-filter form-reading-row">
                    <Select<String>
                        current={self.filter.clone()}
                        {options}
                        prompt={self.l10n.text("library-folder-filter")}
                        test="library-filter"
                        onchange={onfilter}
                    />
                </row>

                <div class="library-list">
                    <EntityTable
                        test="library-table"
                        columns="minmax(0, 1fr) auto auto auto minmax(0, 1fr) minmax(0, 1fr) auto"
                        empty={shown.is_empty().then(|| self.l10n.text("library-empty"))}
                        empty_test="library-none"
                    >
                        {for shown.iter().map(|recording| self.row(ctx, recording))}
                    </EntityTable>
                </div>
            </column>
        }
    }
}

/// **When a recording was made, in the reader's own zone**, as a date and a
/// time. `started` arrives in epoch milliseconds; a recording with none set --
/// only ever an import that predates this field -- reads as unknown rather
/// than as the epoch.
fn when(started: u64, l10n: &L10n) -> String {
    if started == 0 {
        return l10n.text("library-when-unknown").to_string();
    }

    let date = js_sys::Date::new(&JsValue::from_f64(started as f64));

    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        date.get_full_year(),
        date.get_month() + 1,
        date.get_date(),
        date.get_hours(),
        date.get_minutes(),
    )
}
