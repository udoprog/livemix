use core::cell::Cell;
use core::fmt;
use core::iter;
use core::ops::Deref;

use std::rc::Rc;

pub(crate) use because::Context as CustomContext;
use musli_web::web03::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use yew::html::ImplicitClone;

/// Where a component sends an error it cannot handle. Provided by the root `App`
/// through context, which renders it. Compared by pointer, so handing it down
/// never forces a re-render.
#[derive(Clone)]
pub(crate) struct ErrorSink {
    inner: Rc<yew::Callback<Error>>,
}

impl ErrorSink {
    pub(crate) fn new(callback: yew::Callback<Error>) -> Self {
        Self {
            inner: Rc::new(callback),
        }
    }

    pub(crate) fn emit(&self, error: Error) {
        self.inner.emit(error);
    }
}

impl PartialEq for ErrorSink {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

#[derive(Clone)]
pub(crate) struct RcError {
    error: Rc<Error>,
}

impl ImplicitClone for RcError {}

impl From<Error> for RcError {
    #[inline]
    fn from(error: Error) -> Self {
        Self {
            error: Rc::new(error),
        }
    }
}

impl PartialEq for RcError {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.error, &other.error)
    }
}

impl Deref for RcError {
    type Target = Error;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.error
    }
}

#[derive(because::Error)]
pub(crate) struct Error {
    pub(crate) message: Message,
    source: Option<Box<Source>>,
    /// The row this landed on once the server has logged it. `None` until
    /// that answer comes back, which for one raised while disconnected is not
    /// until the connection is remade -- see [`crate::state::Global`].
    seq: Cell<Option<u64>>,
}

/// One variant per distinct operation, so a failure points at exactly what was
/// being attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, because::Message)]
pub(crate) enum Message {
    #[message("Connection lost; reconnecting")]
    WebSocketError,
    #[message("Reading viewport")]
    ReadingViewport,
    #[message("Positioning menu")]
    PositioningMenu,
    #[message("Decoding state update")]
    DecodingState,
    #[message("Decoding output samples")]
    DecodingSamples,
    #[message("Updating plugin chain")]
    UpdatingPlugins,
    #[message("Updating channel configuration")]
    UpdatingConfig,
    #[message("Setting desktop autostart")]
    SettingAutostart,
    #[message("Restarting livemix")]
    Restarting,
    #[message("Desktop autostart is unavailable")]
    AutostartUnsupported,
    #[message("Could not resolve the executable for desktop autostart")]
    AutostartResolvingExecutable,
    #[message("Could not create the desktop autostart folder")]
    AutostartCreatingDirectory,
    #[message("Could not write the desktop autostart entry")]
    AutostartWritingEntry,
    #[message("Could not remove the desktop autostart entry")]
    AutostartRemovingEntry,
    #[message("Could not change desktop autostart")]
    AutostartFailed,
    #[message("Restoring a retired take")]
    RestoringRetiredTake,
    #[message("Removing a retired take")]
    RemovingRetiredTake,
    #[message("Removing retired takes")]
    RemovingRetiredTakes,
    #[message("Updating mix state")]
    UpdatingMix,
    #[message("RemovingTrack")]
    RemovingTrack,
    #[message("EditingTakes")]
    EditingTakes,
    #[message("JoiningTakes")]
    JoiningTakes,
    #[message("CuttingTake")]
    CuttingTake,
    #[message("Undo partially applied")]
    UndoPartial,
    #[message("Undo made no changes")]
    UndoNothing,
    #[message("Redo partially applied")]
    RedoPartial,
    #[message("Redo made no changes")]
    RedoNothing,
    #[message("Updating port")]
    UpdatingPort,
    #[message("Updating bus")]
    UpdatingBus,
    #[message("Updating routing")]
    UpdatingRouting,
    #[message("Updating graph links")]
    UpdatingGraphLinks,
    #[message("Saving mixer layout")]
    SavingLayout,
    #[message("Updating session")]
    UpdatingSession,
    #[message("Joining session")]
    JoiningSession,
    #[message("Sending to session")]
    SendingToSession,
    #[message("Removing session")]
    RemovingSession,
    #[message("The default session cannot be removed")]
    RemovingDefaultSession,
    #[message("Updating session settings")]
    UpdatingSessionSettings,
    #[message("Setting the graph quantum")]
    ForcingQuantum,
    #[message("Importing a take")]
    Importing,
    #[message("Import needs a recordings folder")]
    ImportNoDirectory,
    #[message("The file is not a supported take")]
    ImportInvalidTake,
    #[message("The destination lane no longer exists")]
    ImportNoLane,
    #[message("Import failed on the server")]
    ImportFailed,
    #[message("Drawing a take")]
    Painting,
    #[message("Placing a library recording")]
    PlacingLibraryTake,
    #[message("Reading the log")]
    ReadingLogs,
    #[message("Listing folders")]
    ListingFolders,
    #[message("Listing the desk's controls")]
    ListingControls,
    #[message("Exporting the desk")]
    ExportingDesk,
    #[message("Importing a desk")]
    ImportingDesk,
    #[message("Reading MIDI traffic")]
    ReadingMidi,
    #[message("Reading the removed recordings")]
    ReadingRetired,
    #[message("Playing a note")]
    PlayingNote,
    #[message("Playing a take")]
    PlayingTake,
    #[message("RevealMissingRecording")]
    RevealMissingRecording,
    #[message("RevealMissingDirectory")]
    RevealMissingDirectory,
    #[message("RevealLaunchFailed")]
    RevealLaunchFailed,
    #[message("Rebuilding a take's waveform")]
    RebuildingPeaks,
    #[message("Checking a recording's file")]
    CheckingRecording,
    #[message("Repairing a recording's file")]
    RepairingRecording,
    #[message("Removing a recording from the library")]
    RemovingRecording,
    #[message("Converting a recording to FLAC")]
    ConvertingRecording,
    #[message("RelinkingRecording")]
    RelinkingRecording,
    #[message("Reading the library")]
    ReadingLibrary,
    #[message("Reading the projects")]
    ReadingProjects,
    #[message("Updating a project")]
    UpdatingProject,
    #[message("Updating the library")]
    UpdatingLibrary,
    #[message("MIDI Learn timed out")]
    MidiLearnTimedOut,
    #[message("Renaming a recording")]
    RenamingRecording,
    #[message("Moving a recording")]
    MovingRecording,
}

impl Message {
    /// The Fluent key for this message. The `#[message(...)]` strings above stay
    /// as the English source and the logging/`Debug` text; this is what the UI
    /// renders through [`crate::l10n::Phrases`].
    pub(crate) fn key(&self) -> &'static str {
        match self {
            Message::WebSocketError => "err-websocket",
            Message::ReadingViewport => "err-reading-viewport",
            Message::PositioningMenu => "err-positioning-menu",
            Message::DecodingState => "err-decoding-state",
            Message::DecodingSamples => "err-decoding-samples",
            Message::UpdatingPlugins => "err-updating-plugins",
            Message::UpdatingConfig => "err-updating-config",
            Message::SettingAutostart => "err-setting-autostart",
            Message::Restarting => "err-restarting",
            Message::AutostartUnsupported => "err-autostart-unsupported",
            Message::AutostartResolvingExecutable => "err-autostart-executable",
            Message::AutostartCreatingDirectory => "err-autostart-directory",
            Message::AutostartWritingEntry => "err-autostart-writing",
            Message::AutostartRemovingEntry => "err-autostart-removing",
            Message::AutostartFailed => "err-autostart-failed",
            Message::RestoringRetiredTake => "err-restoring-retired-take",
            Message::RemovingRetiredTake => "err-removing-retired-take",
            Message::RemovingRetiredTakes => "err-removing-retired-takes",
            Message::UpdatingMix => "err-updating-mix",
            Message::RemovingTrack => "err-removing-track",
            Message::EditingTakes => "err-editing-takes",
            Message::JoiningTakes => "err-joining-takes",
            Message::CuttingTake => "err-cutting-take",
            Message::UndoPartial => "err-undo-partial",
            Message::UndoNothing => "err-undo-nothing",
            Message::RedoPartial => "err-redo-partial",
            Message::RedoNothing => "err-redo-nothing",
            Message::UpdatingPort => "err-updating-port",
            Message::UpdatingBus => "err-updating-bus",
            Message::UpdatingRouting => "err-updating-routing",
            Message::UpdatingGraphLinks => "err-updating-graph-links",
            Message::SavingLayout => "err-saving-layout",
            Message::UpdatingSession => "err-updating-session",
            Message::JoiningSession => "err-joining-session",
            Message::SendingToSession => "err-sending-to-session",
            Message::RemovingSession => "err-removing-session",
            Message::RemovingDefaultSession => "err-removing-default-session",
            Message::UpdatingSessionSettings => "err-updating-session-settings",
            Message::ForcingQuantum => "err-forcing-quantum",
            Message::Importing => "err-importing",
            Message::ImportNoDirectory => "err-import-no-directory",
            Message::ImportInvalidTake => "err-import-invalid-take",
            Message::ImportNoLane => "err-import-no-lane",
            Message::ImportFailed => "err-import-failed",
            Message::Painting => "err-painting",
            Message::PlacingLibraryTake => "err-placing-library-take",
            Message::ReadingLogs => "err-reading-logs",
            Message::ListingFolders => "err-listing-folders",
            Message::ListingControls => "err-listing-controls",
            Message::ExportingDesk => "err-exporting-desk",
            Message::ImportingDesk => "err-importing-desk",
            Message::ReadingMidi => "err-reading-midi",
            Message::ReadingRetired => "err-reading-retired",
            Message::PlayingNote => "err-playing-note",
            Message::PlayingTake => "err-playing-take",
            Message::RevealMissingRecording => "err-reveal-missing-recording",
            Message::RevealMissingDirectory => "err-reveal-missing-directory",
            Message::RevealLaunchFailed => "err-reveal-launch-failed",
            Message::RebuildingPeaks => "err-rebuilding-peaks",
            Message::CheckingRecording => "err-checking-recording",
            Message::RepairingRecording => "err-repairing-recording",
            Message::RemovingRecording => "err-removing-recording",
            Message::ConvertingRecording => "err-converting-recording",
            Message::RelinkingRecording => "err-relinking-recording",
            Message::ReadingLibrary => "err-reading-library",
            Message::ReadingProjects => "err-reading-projects",
            Message::UpdatingProject => "err-updating-project",
            Message::UpdatingLibrary => "err-updating-library",
            Message::MidiLearnTimedOut => "err-midi-learn-timeout",
            Message::RenamingRecording => "err-renaming-recording",
            Message::MovingRecording => "err-moving-recording",
        }
    }
}

/// Map the import endpoint's stable HTTP refusal statuses to localized UI text.
pub(crate) fn import_message(status: u16) -> Message {
    match status {
        409 => Message::ImportNoDirectory,
        400 => Message::ImportInvalidTake,
        404 => Message::ImportNoLane,
        _ => Message::ImportFailed,
    }
}

#[cfg(test)]
mod import_tests {
    use super::{Message, import_message};

    #[test]
    fn import_refusals_use_specific_messages() {
        assert_eq!(import_message(409), Message::ImportNoDirectory);
        assert_eq!(import_message(400), Message::ImportInvalidTake);
        assert_eq!(import_message(404), Message::ImportNoLane);
        assert_eq!(import_message(500), Message::ImportFailed);
    }
}

impl Error {
    /// Create a user-facing outcome with no duplicate, non-localized cause.
    pub(crate) fn bare(message: Message) -> Self {
        Self::from(message)
    }
}

/// Select the localized outcome shown after a history request completes.
pub(crate) fn undo_message(redo: bool, applied: bool, partial: bool) -> Option<Message> {
    if partial {
        Some(if redo {
            Message::RedoPartial
        } else {
            Message::UndoPartial
        })
    } else if !applied {
        Some(if redo {
            Message::RedoNothing
        } else {
            Message::UndoNothing
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use core::error::Error as _;

    use musli_web::web03::prelude::*;

    use super::{Error, Message, undo_message};

    /// `Error::new` keeps the cause it was handed instead of rendering it to a
    /// line. Rendering it was what left a failed decode reading `Decoding state
    /// update: Encoding error when decoding packet` with nothing behind it,
    /// when the cause underneath names the variant it choked on -- the one
    /// thing that says the page is speaking an older protocol than the desk.
    #[test]
    fn a_cause_is_kept_rather_than_rendered() {
        let error = Error::new(
            Message::DecodingState,
            ws::Error::message("Type ReapFailed expected tag 0"),
        );

        let cause = error.source().expect("the cause was dropped");

        assert!(
            cause.downcast_ref::<ws::Error>().is_some(),
            "the cause was rendered to a line instead of being kept, so \
             anything it carried underneath is gone"
        );

        assert_eq!(
            error.log_line(),
            "Decoding state update: Type ReapFailed expected tag 0"
        );
    }

    /// A detail written here rather than handed to us still reads as one line.
    #[test]
    fn a_detail_of_our_own_still_reads_as_one_line() {
        let error = Error::new(Message::ReadingViewport, "the window");
        assert_eq!(error.log_line(), "Reading viewport: the window");
    }

    #[test]
    fn session_outcomes_have_operation_specific_localized_keys() {
        assert_eq!(Message::JoiningSession.key(), "err-joining-session");
        assert_eq!(Message::SendingToSession.key(), "err-sending-to-session");
        assert_eq!(Message::RemovingSession.key(), "err-removing-session");
        assert_eq!(
            Message::UpdatingSessionSettings.key(),
            "err-updating-session-settings"
        );
    }

    #[test]
    fn history_outcomes_choose_direction_and_result() {
        assert_eq!(undo_message(false, true, true), Some(Message::UndoPartial));
        assert_eq!(
            undo_message(false, false, false),
            Some(Message::UndoNothing)
        );
        assert_eq!(undo_message(true, true, true), Some(Message::RedoPartial));
        assert_eq!(undo_message(true, false, false), Some(Message::RedoNothing));
        assert_eq!(undo_message(false, true, false), None);
    }
}

impl Error {
    /// An error under a message of our own, keeping what was handed to us as
    /// its cause rather than flattening it to a line. A cause with a chain of
    /// its own keeps it, so [`Self::log_line`] reaches the detail underneath
    /// instead of stopping at the summary: a failed decode names the variant it
    /// choked on, which is what says a page is speaking an older protocol than
    /// the desk it reconnected to.
    pub(crate) fn new(message: Message, cause: impl Into<Source>) -> Self {
        Error {
            message,
            source: Some(Box::new(cause.into())),
            seq: Cell::new(None),
        }
    }

    pub(crate) fn sources(&self) -> impl Iterator<Item = &dyn core::error::Error> {
        iter::successors(Some(self as &dyn core::error::Error), |e| e.source())
    }

    /// The row this error was written to has come back from the server. Set
    /// once, when that answer arrives.
    pub(crate) fn set_seq(&self, seq: u64) {
        self.seq.set(Some(seq));
    }

    /// The row to jump the Logs window to, once the server has answered.
    pub(crate) fn seq(&self) -> Option<u64> {
        self.seq.get()
    }

    /// This error and every cause behind it, on one line, the way the log
    /// reads causes for anything else it reports.
    pub(crate) fn log_line(&self) -> String {
        let mut sources = self.sources().map(|e| e.to_string());
        let mut line = sources.next().unwrap_or_default();

        for source in sources {
            line.push_str(": ");
            line.push_str(&source);
        }

        line
    }
}

impl From<ws::Error> for Error {
    fn from(e: ws::Error) -> Self {
        Error {
            message: Message::WebSocketError,
            source: Some(Box::new(Source::Web(e))),
            seq: Cell::new(None),
        }
    }
}

#[derive(Debug, because::Source)]
pub(crate) enum Source {
    Web(ws::Error),
    #[source(display)]
    Detail(String),
    #[source(display)]
    JsValue(Thrown),
}

/// A value thrown by JavaScript. An `Error` reads as its name and message,
/// since the stack its `Debug` carries would break the one line a cause gets.
#[derive(Debug)]
pub(crate) struct Thrown(JsValue);

impl fmt::Display for Thrown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(error) = self.0.dyn_ref::<js_sys::Error>() {
            return write!(f, "{}: {}", error.name(), error.message());
        }

        match self.0.as_string() {
            Some(text) => f.write_str(&text),
            None => fmt::Debug::fmt(&self.0, f),
        }
    }
}

impl From<JsValue> for Source {
    fn from(e: JsValue) -> Self {
        Source::JsValue(Thrown(e))
    }
}

impl From<&str> for Source {
    fn from(detail: &str) -> Self {
        Source::Detail(detail.to_owned())
    }
}

impl From<std::rc::Rc<str>> for Source {
    fn from(detail: std::rc::Rc<str>) -> Self {
        Source::Detail(detail.to_string())
    }
}

impl From<yew::AttrValue> for Source {
    fn from(detail: yew::AttrValue) -> Self {
        Source::Detail(detail.to_string())
    }
}
