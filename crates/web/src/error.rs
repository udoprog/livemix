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
}

/// One variant per distinct operation, so a failure points at exactly what was
/// being attempted.
#[derive(Debug, Clone, Copy, Display)]
pub(crate) enum Message {
    #[display("WebSocket Error")]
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
    #[display("Updating mix state")]
    UpdatingMix,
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
    #[display("Setting the graph quantum")]
    ForcingQuantum,
    #[display("Importing a take")]
    Importing,
    #[display("Drawing a take")]
    Painting,
    #[display("Reading the log")]
    ReadingLogs,
    #[display("Reading MIDI traffic")]
    ReadingMidi,
    #[display("Reading the set-aside takes")]
    ReadingRetired,
    #[display("Playing a note")]
    PlayingNote,
    #[display("Playing a take")]
    PlayingTake,
    #[display("Opening a take's folder")]
    RevealingTake,
    #[display("Rebuilding a take's waveform")]
    RebuildingPeaks,
    #[display("Reading the library")]
    ReadingLibrary,
    #[display("Updating the library")]
    UpdatingLibrary,
}

impl Message {
    /// The Fluent key for this message. The `#[display(...)]` strings above stay
    /// as the English source and the logging/`Debug` text; this is what the UI
    /// renders through [`crate::l10n::L10n`].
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
            Message::UpdatingMix => "err-updating-mix",
            Message::UpdatingPort => "err-updating-port",
            Message::UpdatingBus => "err-updating-bus",
            Message::UpdatingRouting => "err-updating-routing",
            Message::UpdatingGraphLinks => "err-updating-graph-links",
            Message::SavingLayout => "err-saving-layout",
            Message::UpdatingSession => "err-updating-session",
            Message::ForcingQuantum => "err-forcing-quantum",
            Message::Importing => "err-importing",
            Message::Painting => "err-painting",
            Message::ReadingLogs => "err-reading-logs",
            Message::ReadingMidi => "err-reading-midi",
            Message::ReadingRetired => "err-reading-retired",
            Message::PlayingNote => "err-playing-note",
            Message::PlayingTake => "err-playing-take",
            Message::RevealingTake => "err-revealing-take",
            Message::RebuildingPeaks => "err-rebuilding-peaks",
            Message::ReadingLibrary => "err-reading-library",
            Message::UpdatingLibrary => "err-updating-library",
        }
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
            }),
        }
    }
}

impl Error {
    /// An error with a detail line of our own, for the cases where the failure is
    /// something we noticed rather than something a call handed us.
    pub(crate) fn new(message: Message, detail: impl fmt::Display) -> Self {
        Error {
            message,
            source: Some(Box::new(Source::Detail(Detail(detail.to_string())))),
        }
    }

    pub(crate) fn sources(&self) -> impl Iterator<Item = &dyn core::error::Error> {
        iter::successors(Some(self as &dyn core::error::Error), |e| e.source())
    }
}

/// A message we wrote ourselves, so it renders alongside the causes that came
/// from elsewhere.
#[derive(Debug)]
struct Detail(String);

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
            .finish()
    }
}

impl From<ws::Error> for Error {
    fn from(e: ws::Error) -> Self {
        Error {
            message: Message::WebSocketError,
            source: Some(Box::new(Source::Web(e))),
        }
    }
}

#[derive(Debug)]
enum Source {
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

impl core::error::Error for Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self.source.as_ref()?.as_ref() {
            Source::Web(e) => Some(e),
            Source::Detail(e) => Some(e),
            Source::JsValue(..) => None,
        }
    }
}
