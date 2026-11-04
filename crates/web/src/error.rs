use core::cell::Cell;
use core::fmt;
use core::iter;
use core::ops::Deref;

use std::rc::Rc;

use derive_more::Display;
use musli_web::web03::prelude::*;
use wasm_bindgen::JsValue;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
pub(crate) enum Message {
    #[display("Connection lost; reconnecting")]
    WebSocketError,
    #[display("Missing window")]
    MissingWindow,
    #[display("Reading viewport")]
    ReadingViewport,
    #[display("Positioning menu")]
    PositioningMenu,
    #[display("Decoding state update")]
    DecodingState,
    #[display("Decoding output samples")]
    DecodingSamples,
    #[display("Updating plugin chain")]
    UpdatingPlugins,
    #[display("Updating channel configuration")]
    UpdatingConfig,
    #[display("Setting desktop autostart")]
    SettingAutostart,
    #[display("Restarting livemix")]
    Restarting,
    #[display("Desktop autostart is unavailable")]
    AutostartUnsupported,
    #[display("Could not resolve the executable for desktop autostart")]
    AutostartResolvingExecutable,
    #[display("Could not create the desktop autostart folder")]
    AutostartCreatingDirectory,
    #[display("Could not write the desktop autostart entry")]
    AutostartWritingEntry,
    #[display("Could not remove the desktop autostart entry")]
    AutostartRemovingEntry,
    #[display("Could not change desktop autostart")]
    AutostartFailed,
    #[display("Restoring a retired take")]
    RestoringRetiredTake,
    #[display("Removing a retired take")]
    RemovingRetiredTake,
    #[display("Removing retired takes")]
    RemovingRetiredTakes,
    #[display("Updating mix state")]
    UpdatingMix,
    RemovingTrack,
    EditingTakes,
    JoiningTakes,
    CuttingTake,
    #[display("Undo partially applied")]
    UndoPartial,
    #[display("Undo made no changes")]
    UndoNothing,
    #[display("Redo partially applied")]
    RedoPartial,
    #[display("Redo made no changes")]
    RedoNothing,
    #[display("Updating port")]
    UpdatingPort,
    #[display("Updating bus")]
    UpdatingBus,
    #[display("Updating routing")]
    UpdatingRouting,
    #[display("Updating graph links")]
    UpdatingGraphLinks,
    #[display("Saving mixer layout")]
    SavingLayout,
    #[display("Updating session")]
    UpdatingSession,
    #[display("Joining session")]
    JoiningSession,
    #[display("Sending to session")]
    SendingToSession,
    #[display("Removing session")]
    RemovingSession,
    #[display("The default session cannot be removed")]
    RemovingDefaultSession,
    #[display("Updating session settings")]
    UpdatingSessionSettings,
    #[display("Setting the graph quantum")]
    ForcingQuantum,
    #[display("Importing a take")]
    Importing,
    #[display("Import needs a recordings folder")]
    ImportNoDirectory,
    #[display("The file is not a supported take")]
    ImportInvalidTake,
    #[display("The destination lane no longer exists")]
    ImportNoLane,
    #[display("Import failed on the server")]
    ImportFailed,
    #[display("Drawing a take")]
    Painting,
    #[display("Placing a library recording")]
    PlacingLibraryTake,
    #[display("Reading the log")]
    ReadingLogs,
    #[display("Listing folders")]
    ListingFolders,
    #[display("Listing the desk's controls")]
    ListingControls,
    #[display("Exporting the desk")]
    ExportingDesk,
    #[display("Importing a desk")]
    ImportingDesk,
    #[display("Reading MIDI traffic")]
    ReadingMidi,
    #[display("Reading the removed recordings")]
    ReadingRetired,
    #[display("Playing a note")]
    PlayingNote,
    #[display("Playing a take")]
    PlayingTake,
    RevealMissingRecording,
    RevealMissingDirectory,
    RevealLaunchFailed,
    #[display("Rebuilding a take's waveform")]
    RebuildingPeaks,
    #[display("Checking a recording's file")]
    CheckingRecording,
    #[display("Repairing a recording's file")]
    RepairingRecording,
    #[display("Removing a recording from the library")]
    RemovingRecording,
    #[display("Converting a recording to FLAC")]
    ConvertingRecording,
    RelinkingRecording,
    #[display("Reading the library")]
    ReadingLibrary,
    #[display("Reading the projects")]
    ReadingProjects,
    #[display("Updating a project")]
    UpdatingProject,
    #[display("Updating the library")]
    UpdatingLibrary,
    #[display("MIDI Learn timed out")]
    MidiLearnTimedOut,
    #[display("Renaming a recording")]
    RenamingRecording,
    #[display("Moving a recording")]
    MovingRecording,
}

impl Message {
    /// The Fluent key for this message. The `#[display(...)]` strings above stay
    /// as the English source and the logging/`Debug` text; this is what the UI
    /// renders through [`crate::l10n::Phrases`].
    pub(crate) fn key(&self) -> &'static str {
        match self {
            Message::WebSocketError => "err-websocket",
            Message::MissingWindow => "err-missing-window",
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
        Self {
            message,
            source: None,
            seq: Cell::new(None),
        }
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
        let error = Error::new(Message::MissingWindow, "the window");
        assert_eq!(error.log_line(), "Missing window: the window");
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

pub(crate) trait CustomContext<T> {
    fn context(self, message: Message) -> Result<T, Error>;
}

impl<T, E> CustomContext<T> for Result<T, E>
where
    Source: From<E>,
{
    #[inline]
    fn context(self, message: Message) -> Result<T, Error> {
        match self {
            Ok(t) => Ok(t),
            Err(e) => Err(Error {
                message,
                source: Some(Box::new(Source::from(e))),
                seq: Cell::new(None),
            }),
        }
    }
}

impl<T> CustomContext<T> for Option<T> {
    #[inline]
    fn context(self, message: Message) -> Result<T, Error> {
        match self {
            Some(value) => Ok(value),
            None => Err(Error {
                message,
                source: None,
                seq: Cell::new(None),
            }),
        }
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

/// A message we wrote ourselves, so it renders alongside the causes that came
/// from elsewhere.
#[derive(Debug)]
pub(crate) struct Detail(String);

impl fmt::Display for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl core::error::Error for Detail {}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(f)
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Error")
            .field("message", &self.message.to_string())
            .field("source", &self.source)
            .field("seq", &self.seq.get())
            .finish()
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

#[derive(Debug)]
pub(crate) enum Source {
    Web(ws::Error),
    Detail(Detail),
    #[expect(dead_code, reason = "carried for the Debug rendering, never read back")]
    JsValue(JsValue),
}

impl From<ws::Error> for Source {
    fn from(e: ws::Error) -> Self {
        Source::Web(e)
    }
}

impl From<JsValue> for Source {
    fn from(e: JsValue) -> Self {
        Source::JsValue(e)
    }
}

impl From<String> for Source {
    fn from(detail: String) -> Self {
        Source::Detail(Detail(detail))
    }
}

impl From<&str> for Source {
    fn from(detail: &str) -> Self {
        Source::Detail(Detail(detail.to_owned()))
    }
}

impl From<std::rc::Rc<str>> for Source {
    fn from(detail: std::rc::Rc<str>) -> Self {
        Source::Detail(Detail(detail.to_string()))
    }
}

impl From<yew::AttrValue> for Source {
    fn from(detail: yew::AttrValue) -> Self {
        Source::Detail(Detail(detail.to_string()))
    }
}

impl core::error::Error for Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self.source.as_ref()?.as_ref() {
            Source::Web(e) => Some(e),
            Source::Detail(e) => Some(e),
            Source::JsValue(..) => None,
        }
    }
}
