//! Opening streams, and asking the machine what it has, off the audio thread.
//!
//! **Opening a device is slow, and the audio thread has a deadline.** One
//! `Stream::open` is an activation and up to four `Initialize` attempts, each
//! preceded by a round trip into the audio service, and a repatch may open
//! several. Done on the audio thread, that is tens of milliseconds in which the
//! streams carried across the repatch — the ones on strips nobody touched, kept
//! running precisely so they would not hear a gap — are served by nobody, and
//! on a three-millisecond period they run dry. The same for a device event,
//! which asks every endpoint on the machine what it is mixing at and what
//! periods it will take: a handful of activations and two RPCs each, in the
//! middle of a cycle.
//!
//! So both are done here, on a thread of their own, and handed over. **Both
//! sides are multithreaded apartments**, which is what makes handing a stream
//! over sound: an interface pointer taken in an MTA may be used from any other
//! MTA thread without marshalling, and this thread enters one of its own for
//! exactly that reason. See [`Stream`]'s `Send` impl, which is the whole of the
//! promise being made.
//!
//! What comes back is a stream that has been opened and not started, or a
//! description of every endpoint. Starting, wiring into the wait, and
//! publishing all stay on the audio thread, which is where the state they touch
//! lives. A response rings the notify doorbell, so the audio thread hears it in
//! the same wait it hears everything else in.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::SetEvent;

use super::com::{Apartment, Threading};
use super::device::{Devices, Flow};
use super::stream::{Described, Rate, Stream};

/// What one open stream is keyed by, which is what the binding names: the
/// published name, and which side of the desk it is on.
pub(super) type Key = (String, api::Direction);

/// Something the audio thread wants done that it must not do itself.
pub(super) enum Request {
    /// Open one endpoint, exactly as `bind` would have.
    Open {
        key: Key,
        /// The endpoint's own identifier, undecorated: what the machine is
        /// asked for.
        id: String,
        flow: Flow,
        rate: Rate,
        period: Option<u32>,
        loopback: bool,
    },
    /// Describe every endpoint on the machine.
    Describe,
}

/// What the helper answers with.
pub(super) enum Response {
    /// One endpoint, opened or refused, with what it was asked for echoed back
    /// so the audio thread can tell whether that is still what it wants.
    Opened {
        key: Key,
        rate: Rate,
        period: Option<u32>,
        stream: Result<Stream>,
    },
    /// Every endpoint, described.
    Described(Result<Vec<Described>>),
}

/// The doorbell to ring, as a bare handle.
///
/// A kernel object the OS already serialises, owned by the application and
/// outliving every audio thread — the same reasoning as the notification
/// object's. Wrapped so the promise is written once.
struct Doorbell(HANDLE);

// SAFETY: An event handle is not tied to the thread that made it, and `SetEvent`
// is a call the kernel serialises.
unsafe impl Send for Doorbell {}

impl Doorbell {
    fn ring(&self) {
        // SAFETY: A manual-reset event owned by the application, which outlives
        // this thread; see the type.
        unsafe {
            SetEvent(self.0);
        }
    }
}

/// The helper thread, and the two channels to it.
///
/// **Field order is drop order, and it matters.** The sender goes first, which
/// is what ends the helper's loop; the thread is then joined, so a stream still
/// being opened when the backend goes down is dropped on the thread that
/// opened it rather than leaked.
pub(super) struct Opener {
    requests: Sender<Request>,
    responses: Receiver<Response>,
    thread: Option<JoinHandle<()>>,
}

impl Opener {
    /// Start the helper, ringing `doorbell` for every answer.
    pub(super) fn new(doorbell: HANDLE) -> Result<Self> {
        let (requests, inbox) = mpsc::channel::<Request>();
        let (outbox, responses) = mpsc::channel::<Response>();
        let doorbell = Doorbell(doorbell);

        let thread = thread::Builder::new()
            .name("livemix-opener".into())
            .spawn(move || serve(inbox, outbox, doorbell))
            .context("spawning the thread that opens endpoints")?;

        Ok(Self {
            requests,
            responses,
            thread: Some(thread),
        })
    }

    /// Ask for something. The answer arrives through [`Opener::take`], after
    /// the doorbell has been rung.
    ///
    /// A helper that has gone is a refusal that will never be answered, which
    /// the caller has to treat as a synchronous job; hence the result.
    pub(super) fn ask(&self, request: Request) -> Result<()> {
        self.requests
            .send(request)
            .map_err(|_| anyhow::anyhow!("the thread that opens endpoints has gone"))
    }

    /// Every answer that has arrived, without waiting for more, and whether
    /// the helper is still there to answer at all.
    ///
    /// The second matters: a request sent to a helper that has since gone is
    /// one that will never be answered, and a caller waiting for it would wait
    /// for ever.
    pub(super) fn take(&self, into: &mut Vec<Response>) -> bool {
        loop {
            match self.responses.try_recv() {
                Ok(response) => into.push(response),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }
}

impl Drop for Opener {
    fn drop(&mut self) {
        // Dropping the sender is what ends the loop; see the field order. A
        // thread that panicked has already said so, and there is nothing here
        // to add to it.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The helper's whole life: enter an apartment, answer requests until the
/// backend goes.
fn serve(inbox: Receiver<Request>, outbox: Sender<Response>, doorbell: Doorbell) {
    // Its own apartment, and a multithreaded one: this thread pumps no
    // messages, and an MTA is what lets what it opens be used from the audio
    // thread's MTA without marshalling.
    let _apartment = match Apartment::enter(Threading::Multi) {
        Ok(apartment) => apartment,
        Err(error) => {
            tracing::error!("Could not enter a COM apartment on the opener thread: {error}");
            return;
        }
    };

    let devices = match Devices::new() {
        Ok(devices) => devices,
        Err(error) => {
            tracing::error!("Could not open a device enumerator on the opener thread: {error:#}");
            return;
        }
    };

    for request in inbox {
        let response = match request {
            Request::Open {
                key,
                id,
                flow,
                rate,
                period,
                loopback,
            } => {
                let stream = devices
                    .by_id(&id, flow)
                    .and_then(|endpoint| Stream::open(&endpoint, rate, period, loopback));

                Response::Opened {
                    key,
                    rate,
                    period,
                    stream,
                }
            }
            Request::Describe => Response::Described(Stream::describe_all(&devices)),
        };

        if outbox.send(response).is_err() {
            // The backend has gone; so has any reason to go on.
            return;
        }

        doorbell.ring();
    }
}
