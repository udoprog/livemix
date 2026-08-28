//! Opening streams, and asking the machine what it has, off the audio thread.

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
    Open {
        key: Key,
        id: String,
        flow: Flow,
        rate: Rate,
        period: Option<u32>,
        loopback: bool,
    },
    Describe,
}

/// What the helper answers with.
pub(super) enum Response {
    Opened {
        key: Key,
        rate: Rate,
        period: Option<u32>,
        stream: Result<Stream>,
    },
    Described(Result<Vec<Described>>),
}

/// The doorbell to ring, as a bare handle.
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
    pub(super) fn ask(&self, request: Request) -> Result<()> {
        self.requests
            .send(request)
            .map_err(|_| anyhow::anyhow!("the thread that opens endpoints has gone"))
    }

    /// Every answer that has arrived, without waiting for more, and whether
    /// the helper is still there to answer at all.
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
