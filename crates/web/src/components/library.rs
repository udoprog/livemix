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
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{HtmlInputElement, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::{Choice, EntityTable, Select, TextInput};
use crate::ctx::link_ctx;
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::recording_player_target;
use crate::ui::{OpenWindows, SizeWatch, TakeFolder, TakeLocation};

/// Below this, the entity table's columns cannot hold what they are asked to
/// any more, and read a row down instead of across. A docked library is
/// commonly narrower than this: right-docked windows default to a fifth or so
/// of the workspace.
const NARROW_BELOW: f64 = 30.0 * 16.0;

pub(crate) enum Msg {
    SetL10n(L10n),
    Recordings(Rc<Vec<api::LibraryRecording>>),
    SetName(RecordingId, String),
    SetFolder(RecordingId, String),
    SetFilter(String),
    SetWidth(f64),
    SetOpenWindows(OpenWindows),
    Play(RecordingId),
    Import,
    Imported,
    ImportSucceeded(RecordingId, String),
    ImportFailed,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct Library {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    errors: ErrorSink,
    _errors_handle: Option<ContextHandle<ErrorSink>>,
    recordings: Rc<Vec<api::LibraryRecording>>,
    filter: String,
    root: NodeRef,
    size: SizeWatch,
    narrow: bool,
    import_input: NodeRef,
    importing: usize,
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

    /// **What the recording is**, as one short line: the format widget other
    /// windows use is a row of its own boxes and does not fit a docked
    /// column a fifth that wide, so this reads the same locale keys into a
    /// single string instead.
    fn format_summary(&self, recording: &api::LibraryRecording) -> String {
        let rate = self.l10n.msg(
            "format-rate-value",
            &args([("rate", recording.rate.to_string())]),
        );

        if recording.signal.is_midi() {
            return format!("{rate} · {}", self.l10n.text("format-midi-events"));
        }

        let format = self.l10n.text(match recording.format {
            api::SampleFormat::Float32 => "format-float32",
            api::SampleFormat::Int16 => "format-int16",
            api::SampleFormat::Int24 => "format-int24",
            api::SampleFormat::Int32 => "format-int32",
        });

        let channels = self.l10n.msg(
            "library-channels-value",
            &args([("count", recording.channels.max(1).to_string())]),
        );

        format!("{rate} · {channels} · {format}")
    }

    fn row(&self, ctx: &Context<Self>, recording: &api::LibraryRecording) -> Html {
        let link = ctx.link();
        let id = recording.recording_id;
        let uses = self.uses(&recording.uses);

        let playable =
            !recording.signal.is_midi() && recording_player_target(&self.global, id).is_some();

        let onname = link.callback(move |name| Msg::SetName(id, name));
        let onfolder = link.callback(move |folder| Msg::SetFolder(id, folder));

        let length =
            crate::components::timecode(recording.frames as f64 / f64::from(recording.rate.max(1)));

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

                <span class="entity-cell" data-test="library-length">{length}</span>

                <span class="entity-cell" data-test="library-format">
                    {self.format_summary(recording)}
                </span>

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
                    if playable {
                        <button
                            type="button"
                            class="entity-action"
                            data-test="library-play"
                            title={self.l10n.text("library-play")}
                            onclick={link.callback(move |_: MouseEvent| Msg::Play(id))}
                        >
                            <icon name="play" />
                        </button>
                    }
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

    /// Send one file to the server to become a recording in the library
    /// alone -- stored, listed, playable, organized, but placed on no lane.
    /// The current folder filter, if any, is where it lands.
    fn import(&self, ctx: &Context<Self>, file: &web_sys::File) {
        let request = match web_sys::XmlHttpRequest::new() {
            Ok(request) => request,
            Err(error) => {
                self.errors
                    .emit(Error::new(Message::Importing, format!("{error:?}")));
                ctx.link().send_message(Msg::ImportFailed);
                return;
            }
        };

        if let Err(error) = request.open_with_async("POST", "/tracks/import", true) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed);
            return;
        }

        let errors = self.errors.clone();
        let watching = request.clone();
        let folder = self.filter.clone();
        let done = ctx
            .link()
            .callback(move |id: Option<RecordingId>| match id {
                Some(id) => Msg::ImportSucceeded(id, folder.clone()),
                None => Msg::ImportFailed,
            });

        let onload = Closure::<dyn FnMut()>::new(move || {
            let status = watching.status().unwrap_or(0);

            if !(200..300).contains(&status) {
                let detail = watching.response_text().ok().flatten().unwrap_or_default();
                errors.emit(Error::new(Message::Importing, detail));
                done.emit(None);
                return;
            }

            let id = watching
                .response_text()
                .ok()
                .flatten()
                .and_then(|text| text.parse::<RecordingId>().ok());

            done.emit(id);
        });

        request.set_onload(Some(onload.as_ref().unchecked_ref()));
        onload.forget();

        if let Err(error) = request.send_with_opt_blob(Some(file)) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed);
        }
    }
}

impl Component for Library {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));
        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));
        let (errors, _errors_handle) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        let library = Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            errors,
            _errors_handle,
            recordings: Rc::new(Vec::new()),
            filter: String::new(),
            root: NodeRef::default(),
            size: SizeWatch::new(),
            narrow: false,
            import_input: NodeRef::default(),
            importing: 0,
        };

        library.ask(ctx);
        library
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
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
            Msg::SetWidth(width) => {
                let narrow = width < NARROW_BELOW;

                if narrow == self.narrow {
                    return false;
                }

                self.narrow = narrow;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::Play(id) => {
                self.open_windows.play_recording(id);
                false
            }
            Msg::Import => {
                if let Some(input) = self.import_input.cast::<HtmlInputElement>() {
                    input.set_value("");
                    input.click();
                }
                false
            }
            Msg::Imported => {
                let Some(input) = self.import_input.cast::<HtmlInputElement>() else {
                    return false;
                };

                let Some(files) = input.files() else {
                    return false;
                };

                for index in 0..files.length() {
                    let Some(file) = files.get(index) else {
                        continue;
                    };

                    self.importing += 1;
                    self.import(ctx, &file);
                }

                true
            }
            Msg::ImportSucceeded(id, folder) => {
                self.importing = self.importing.saturating_sub(1);

                if !folder.is_empty() {
                    self.global.set_recording_folder(id, folder);
                }

                self.ask(ctx);
                true
            }
            Msg::ImportFailed => {
                self.importing = self.importing.saturating_sub(1);
                true
            }
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.size
            .measure(&self.root, ctx.link().callback(Msg::SetWidth));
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
            <column class="library-page" ref={self.root.clone()}>
                <row class="library-filter form-reading-row">
                    <Select<String>
                        current={self.filter.clone()}
                        {options}
                        prompt={self.l10n.text("library-folder-filter")}
                        test="library-filter"
                        onchange={onfilter}
                    />

                    <input
                        ref={self.import_input.clone()}
                        type="file"
                        class="offscreen"
                        accept="audio/wav,audio/x-wav,.wav"
                        multiple={true}
                        data-test="library-import-file"
                        onchange={link.callback(|_: Event| Msg::Imported)}
                    />

                    <button
                        type="button"
                        class="btn"
                        data-test="library-import"
                        title={self.l10n.text("library-import")}
                        onclick={link.callback(|_: MouseEvent| Msg::Import)}
                    >
                        <icon name="arrow-up-tray" />
                        <span>{self.l10n.text("library-import-label")}</span>
                    </button>

                    if self.importing > 0 {
                        <span data-test="library-importing">
                            {self.l10n.msg(
                                "library-importing",
                                &args([("count", self.importing.to_string())]),
                            )}
                        </span>
                    }
                </row>

                <div class={classes!("library-list", self.narrow.then_some("narrow"))}>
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
