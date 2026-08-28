//! One endpoint, opened and running.

use std::ffi::c_void;
use std::ptr;
use std::slice;

use anyhow::{Context, Result, anyhow, bail};
// The periods one endpoint will run its shared-mode engine at, in frames — the
// `api` type and not a copy of it, because the same four numbers are published
// to every client so a buffer-size menu can offer sizes the device will take,
// and that is only true if the menu and the stream round the same way. One
// implementation of `fit` is what makes it so.
use api::Periods;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_E_ENGINE_FORMAT_LOCKED, AUDCLNT_E_ENGINE_PERIODICITY_LOCKED, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDCLNT_STREAMOPTIONS,
    AUDCLNT_STREAMOPTIONS_MATCH_FORMAT, AUDCLNT_STREAMOPTIONS_NONE, AUDCLNT_STREAMOPTIONS_RAW,
    AudioCategory_Other, AudioClientProperties, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows_sys::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows_sys::Win32::Media::Multimedia::{
    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
};
use windows_sys::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows_sys::Win32::System::Threading::CreateEventW;

use super::com::{self, IAudioCaptureClient, IAudioClient, IAudioRenderClient, Ptr};
use super::device::{Devices, Endpoint, Flow};

/// What the engine settled on for one endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) rate: u32,
    pub(super) channels: u16,
    pub(super) mask: u32,
}

/// An event handle this process made and is therefore owed back.
struct Event {
    handle: HANDLE,
}

impl Event {
    /// Auto-reset, unlike the doorbells in [`crate::wake`]: this one is signalled
    /// by the device and consumed by exactly the wait that is listening for it,
    /// so having the wait clear it is the behaviour wanted rather than one to
    /// work around.
    fn new() -> Result<Self> {
        // SAFETY: A nameless event with default security, which is what the two
        // nulls are.
        let handle = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };

        if handle.is_null() {
            bail!(std::io::Error::last_os_error());
        }

        Ok(Self { handle })
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: Ours since `new`, and nothing reads it after this.
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

/// The half of a stream that carries samples, which is one or the other and
/// never both.
enum Service {
    Render(Ptr<IAudioRenderClient>),
    Capture(Ptr<IAudioCaptureClient>),
}

/// How long a block livemix asks for when nobody has said, in milliseconds.
const LOW_LATENCY_MS: u32 = 3;

/// What one open stream was actually given, as the settings page reads it off
/// the device's own row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Granted {
    pub(super) period: u32,
    pub(super) buffer: u32,
}

/// Where a render endpoint stands at the moment it was asked: what it will take,
/// and what it has left to play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Room {
    pub(super) space: u32,
    pub(super) padding: u32,
}

impl Room {
    /// Whether the endpoint has nothing left to play.
    #[inline]
    pub(super) fn dry(self) -> bool {
        self.padding == 0
    }
}

/// An endpoint that has been opened and is ready to be started.
pub(super) struct Stream {
    client: Ptr<IAudioClient>,
    service: Service,
    event: Option<Event>,
    layout: Layout,
    frames: u32,
    period: Option<u32>,
    loopback: bool,
    running: bool,
    captured: bool,
}

// SAFETY: Every interface pointer here was taken in a multithreaded apartment —
// `Stream::open` and `Stream::describe` run only on the audio and opener threads,
// both of which enter one — and an MTA pointer may be used from any MTA thread
// without marshalling. The event handle is a kernel object. Not `Sync`: a stream
// is driven from one thread at a time.
unsafe impl Send for Stream {}

/// What one endpoint says about itself without being opened: what the engine
/// is mixing it at, and what periods it will take. See [`Stream::describe`].
pub(super) struct Described {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) flow: Flow,
    pub(super) layout: Layout,
    pub(super) periods: Option<Periods>,
}

impl Stream {
    /// What the engine is mixing an endpoint at and what periods it will take,
    /// without opening it.
    pub(super) fn describe(endpoint: &Endpoint) -> Result<(Layout, Option<Periods>)> {
        let client = com::activate::<IAudioClient>(&endpoint.device, CLSCTX_ALL)
            .with_context(|| format!("activating an audio client on {}", endpoint.name))?;

        let mut format: *mut WAVEFORMATEX = ptr::null_mut();

        // SAFETY: A live client, and an output written before success is
        // returned.
        unsafe {
            com::ok((client.vtbl().get_mix_format)(client.as_raw(), &mut format))
                .context("asking the endpoint what the engine is mixing at")?;
        }

        // SAFETY: `get_mix_format` succeeded, so this points at a live header.
        let layout = unsafe { read_layout(format) };

        // While the format is still ours to point at, which is why it is answered
        // here. `Ask::Low` because `shared_period` insists on being asked for
        // something; what is wanted is the range.
        //
        // SAFETY: The same live client and header, neither freed until below.
        let (periods, _) = unsafe { shared_period(&client, format, Ask::Low, endpoint) };

        // SAFETY: Ours since `get_mix_format` returned, and read out above.
        unsafe {
            CoTaskMemFree(format.cast::<c_void>());
        }

        let layout = layout.with_context(|| {
            format!(
                "{} is mixing at something other than 32-bit float",
                endpoint.name
            )
        })?;

        Ok((layout, periods))
    }

    /// Describe every active endpoint on the machine, in both flows.
    pub(super) fn describe_all(devices: &Devices) -> Result<Vec<Described>> {
        let mut described = Vec::new();

        for flow in [Flow::Render, Flow::Capture] {
            for endpoint in devices.endpoints(flow)? {
                let (layout, periods) = match Stream::describe(&endpoint) {
                    Ok(answer) => answer,
                    Err(error) => {
                        tracing::warn!(
                            endpoint = %endpoint.name,
                            "Endpoint would not say what it is mixing at: {error:#}"
                        );
                        continue;
                    }
                };

                tracing::debug!(
                    ?flow,
                    id = %endpoint.id,
                    name = %endpoint.name,
                    rate = layout.rate,
                    channels = layout.channels,
                    ?periods,
                    "Endpoint"
                );

                described.push(Described {
                    id: endpoint.id,
                    name: endpoint.name,
                    flow,
                    layout,
                    periods,
                });
            }
        }

        Ok(described)
    }

    /// Open an endpoint in shared mode and wire its event handle up.
    pub(super) fn open(
        endpoint: &Endpoint,
        rate: Rate,
        quantum: Option<u32>,
        loopback: bool,
    ) -> Result<Self> {
        let probe = com::activate::<IAudioClient>(&endpoint.device, CLSCTX_ALL)
            .with_context(|| format!("activating an audio client on {}", endpoint.name))?;

        let mut format: *mut WAVEFORMATEX = ptr::null_mut();

        // SAFETY: A live client, and an output written before success is
        // returned.
        unsafe {
            com::ok((probe.vtbl().get_mix_format)(probe.as_raw(), &mut format))
                .context("asking the endpoint what the engine is mixing at")?;
        }

        // **One question is all this client is for.** Every attempt below opens
        // on a client of its own, because a client whose `Initialize` failed is
        // documented as one to let go of rather than one to ask again — and the
        // properties an attempt sets can only be set on a fresh one.
        drop(probe);

        // A copy of the mix format with the rate changed, when one is wanted that
        // the engine is not already at. Held here so it outlives every call
        // below, which is all `Initialize` needs of it.
        //
        // SAFETY: `get_mix_format` succeeded, so this points at a live
        // `WAVEFORMATEX` whose `cbSize` says how much more follows it.
        let converted = unsafe { retune(format, rate.wanted()) };

        let asked = match &converted {
            Some(owned) => owned.as_ptr().cast::<WAVEFORMATEX>(),
            None => format.cast_const(),
        };

        // Read from both formats before anything below can fail: the engine
        // allocated the mix format and every path out of here owes it back.
        //
        // SAFETY: The engine's own header, and the copy just made from it.
        let layouts = unsafe { (read_layout(format), read_layout(asked)) };

        let retune = match (converted.is_some(), rate) {
            (false, _) | (_, Rate::Engine) => Retune::No,
            (true, Rate::Prefer(_)) => Retune::Prefer,
            (true, Rate::Require(_)) => Retune::Require,
        };

        let attempts = Attempt::all(endpoint.raw, quantum, loopback, retune);

        // SAFETY: Both pointers point at a live format header for the whole of
        // this, the engine's own and the copy made from it above.
        let opened = unsafe { open_somehow(endpoint, format, asked, &attempts) };

        // SAFETY: Ours since `get_mix_format` returned, and read out above.
        unsafe {
            CoTaskMemFree(format.cast::<c_void>());
        }

        let Opened {
            client,
            period,
            format: which,
        } = opened.with_context(|| format!("opening a shared stream on {}", endpoint.name))?;

        // The layout of whichever format the stream actually opened at, which
        // is what the transport is told and what the desk runs at.
        let layout = match which {
            Which::Engine => layouts.0,
            Which::Asked => layouts.1,
        };

        let layout = layout.with_context(|| {
            format!(
                "{} is mixing at something other than 32-bit float",
                endpoint.name
            )
        })?;

        // Only where something will signal it. A loopback stream is polled, so a
        // handle made for it would be one the wait blocked on forever.
        let event = match loopback {
            true => None,
            false => {
                let event = Event::new().with_context(|| {
                    format!("making the event {} is waited on with", endpoint.name)
                })?;

                // SAFETY: A live, initialized client, and a handle that outlives
                // it — see the field order above.
                unsafe {
                    com::ok((client.vtbl().set_event_handle)(
                        client.as_raw(),
                        event.handle,
                    ))
                    .context("handing the endpoint the event it is to signal")?;
                }

                Some(event)
            }
        };

        let mut frames = 0;

        // SAFETY: As above; an output written before success is returned.
        unsafe {
            com::ok((client.vtbl().get_buffer_size)(
                client.as_raw(),
                &mut frames,
            ))
            .context("asking the endpoint how much it holds")?;
        }

        // **A loopback is a render endpoint that is read**, which is the one case
        // where the device's own flow does not decide this: what is wanted is the
        // capture half of a stream opened on a device audio is played *to*.
        let service = match (endpoint.flow, loopback) {
            // Backwards on purpose, and it is the same inversion as everywhere
            // else here: a *render* endpoint is one audio is played into, so
            // livemix writes it; a capture endpoint is one livemix reads.
            (Flow::Render, false) => Service::Render(
                com::service::<IAudioRenderClient>(&client)
                    .context("taking the render half of the stream")?,
            ),
            (Flow::Capture, _) | (Flow::Render, true) => Service::Capture(
                com::service::<IAudioCaptureClient>(&client)
                    .context("taking the capture half of the stream")?,
            ),
        };

        tracing::debug!(
            endpoint = %endpoint.name,
            rate = layout.rate,
            channels = layout.channels,
            frames,
            ?period,
            "Opened a shared stream"
        );

        Ok(Self {
            client,
            service,
            event,
            layout,
            frames,
            period,
            loopback,
            running: false,
            captured: false,
        })
    }

    /// The handle the backend`s wait is built over, where there is one.
    #[inline]
    pub(super) fn event(&self) -> Option<HANDLE> {
        Some(self.event.as_ref()?.handle)
    }

    /// Whether this is a render endpoint being read rather than played into.
    #[inline]
    pub(super) fn loopback(&self) -> bool {
        self.loopback
    }

    #[inline]
    pub(super) fn layout(&self) -> Layout {
        self.layout
    }

    /// How many frames the endpoint holds, which is not how many a cycle moves:
    /// see [`Stream::period`] for that.
    #[inline]
    pub(super) fn frames(&self) -> u32 {
        self.frames
    }

    /// Both numbers this stream was actually given, for the device's row on the
    /// settings page.
    pub(super) fn granted(&self) -> Result<Granted> {
        Ok(Granted {
            period: self.period()?,
            buffer: self.frames(),
        })
    }

    pub(super) fn start(&mut self) -> Result<()> {
        // **Already running is already started.** A stream carried across a
        // repatch is one the device never stopped signalling, and asking it to
        // start again is both an error and a thing to have to think about at
        // every call site.
        if self.running {
            return Ok(());
        }

        // SAFETY: A live, initialized client.
        unsafe {
            com::ok((self.client.vtbl().start)(self.client.as_raw()))
                .context("starting a stream")?;
        }

        self.running = true;
        Ok(())
    }
    /// How many frames the engine expects to move per wake.
    pub(super) fn period(&self) -> Result<u32> {
        if let Some(period) = self.period {
            return Ok(period);
        }

        let mut default = 0i64;
        let mut minimum = 0i64;

        // SAFETY: A live, initialized client, and two outputs written before
        // success is returned.
        unsafe {
            com::ok((self.client.vtbl().get_device_period)(
                self.client.as_raw(),
                &mut default,
                &mut minimum,
            ))
            .context("asking the endpoint what its period is")?;
        }

        // Reference time is 100-nanosecond units, so this is
        // `seconds * rate` with the division left until last to keep it exact.
        let frames = (default.max(0) as u64)
            .saturating_mul(u64::from(self.layout.rate))
            .checked_div(10_000_000)
            .unwrap_or(0);

        Ok(u32::try_from(frames).unwrap_or(u32::MAX).max(1))
    }

    /// Hand over every packet the endpoint has ready, interleaved, answering how
    /// many of them Windows flagged as discontinuous.
    pub(super) fn capture(&mut self, mut visit: impl FnMut(&[f32], bool)) -> Result<u64> {
        let Service::Capture(service) = &self.service else {
            return Ok(0);
        };

        let channels = usize::from(self.layout.channels);
        let mut discontinuities = 0;

        loop {
            let mut packet = 0;

            // SAFETY: A live capture service; an output written on success.
            unsafe {
                com::ok((service.vtbl().get_next_packet_size)(
                    service.as_raw(),
                    &mut packet,
                ))
                .context("asking a capture endpoint what is waiting")?;
            }

            if packet == 0 {
                break;
            }

            let mut data = ptr::null_mut();
            let mut frames = 0;
            let mut flags = 0;

            // SAFETY: As above. The two timestamps are optional and not wanted.
            unsafe {
                com::ok((service.vtbl().get_buffer)(
                    service.as_raw(),
                    &mut data,
                    &mut frames,
                    &mut flags,
                    ptr::null_mut(),
                    ptr::null_mut(),
                ))
                .context("taking a block from a capture endpoint")?;
            }

            // The first packet of a stream carries this by design, so counting the
            // flag would report one fault on every endpoint the moment it opened —
            // which is exactly when somebody is reading it.
            if flags & (AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY as u32) != 0 {
                match self.captured {
                    true => discontinuities += 1,
                    false => self.captured = true,
                }
            } else {
                self.captured = true;
            }

            // **Every path from here owes the buffer back.** A block taken and
            // not released stalls the endpoint permanently, so the visit happens
            // between the two and nothing between them may return early.
            if frames > 0 && !data.is_null() {
                // `SILENT` means the memory is undefined rather than quiet, so
                // what is behind the pointer must not be read at all.
                let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT as u32) != 0;

                // SAFETY: `get_buffer` succeeded, so this is `frames` frames of
                // interleaved float, one per channel of the layout read at open.
                let samples = unsafe {
                    slice::from_raw_parts(
                        data.cast::<f32>(),
                        (frames as usize).saturating_mul(channels),
                    )
                };

                visit(samples, silent);
            }

            // SAFETY: Exactly the block just taken, given back whole.
            unsafe {
                com::ok((service.vtbl().release_buffer)(service.as_raw(), frames))
                    .context("giving a capture block back")?;
            }
        }

        Ok(discontinuities)
    }

    /// How much room a render endpoint has, and how much it is still holding.
    pub(super) fn room(&self) -> Result<Room> {
        // A capture endpoint has no room to write into, and asking is a
        // question about the wrong half of the stream.
        if !matches!(self.service, Service::Render(..)) {
            return Ok(Room {
                space: 0,
                padding: 0,
            });
        }

        let mut padding = 0;

        // SAFETY: A live, initialized client; an output written on success.
        unsafe {
            com::ok((self.client.vtbl().get_current_padding)(
                self.client.as_raw(),
                &mut padding,
            ))
            .context("asking a render endpoint how full it is")?;
        }

        Ok(Room {
            space: self.frames.saturating_sub(padding),
            padding,
        })
    }

    /// Take `frames` frames of room on a render endpoint and fill them.
    pub(super) fn render(&mut self, frames: u32, fill: impl FnOnce(&mut [f32])) -> Result<()> {
        let Service::Render(service) = &self.service else {
            return Ok(());
        };

        if frames == 0 {
            return Ok(());
        }

        let channels = usize::from(self.layout.channels);
        let mut data = ptr::null_mut();

        // SAFETY: A live render service; an output written on success.
        unsafe {
            com::ok((service.vtbl().get_buffer)(
                service.as_raw(),
                frames,
                &mut data,
            ))
            .context("taking room on a render endpoint")?;
        }

        if !data.is_null() {
            // SAFETY: `get_buffer` succeeded, so this is room for `frames`
            // frames of interleaved float. Written, never read: what is there
            // beforehand is the engine's business.
            let samples = unsafe {
                slice::from_raw_parts_mut(
                    data.cast::<f32>(),
                    (frames as usize).saturating_mul(channels),
                )
            };

            fill(samples);
        }

        // SAFETY: Exactly the room just taken, given back whole and filled.
        unsafe {
            com::ok((service.vtbl().release_buffer)(service.as_raw(), frames, 0))
                .context("publishing a block to a render endpoint")?;
        }

        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if !self.running {
            return;
        }

        // SAFETY: A live client that was started.
        unsafe {
            if let Err(error) = com::ok((self.client.vtbl().stop)(self.client.as_raw())) {
                tracing::warn!("Stream would not stop: {error}");
            }
        }
    }
}

/// What rate an endpoint is asked to run at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rate {
    Engine,
    Prefer(u32),
    Require(u32),
}

impl Rate {
    /// The rate asked for, if any.
    fn wanted(self) -> Option<u32> {
        match self {
            Rate::Engine => None,
            Rate::Prefer(rate) | Rate::Require(rate) => Some(rate),
        }
    }
}

/// Whether the format being asked for differs from the engine's, and what to
/// do about it when the engine will not move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Retune {
    No,
    Prefer,
    Require,
}

/// Which of the two format headers one attempt opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Engine,
    Asked,
}

/// What block size one attempt asks an endpoint for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    Wanted(u32),
    Low,
    Engine,
}

/// One way of asking for a stream, and one of several tried in order. See
/// [`Attempt::all`], which is where the order is decided and argued for.
#[derive(Debug, Clone, Copy)]
struct Attempt {
    options: AUDCLNT_STREAMOPTIONS,
    flags: u32,
    quantum: Ask,
    periods: bool,
    format: Which,
}

impl Attempt {
    /// What `next` no longer asks for that this attempt did, in words for the
    /// log.
    fn gives_up(&self, next: &Attempt) -> Vec<&'static str> {
        let mut lost = Vec::new();

        let lost_option = |option: AUDCLNT_STREAMOPTIONS| {
            self.options & option != 0 && next.options & option == 0
        };

        if lost_option(AUDCLNT_STREAMOPTIONS_MATCH_FORMAT) {
            lost.push("the engine at livemix's rate");
        }

        if self.quantum != Ask::Engine && next.quantum == Ask::Engine {
            lost.push("a period of livemix's choosing");
        }

        if lost_option(AUDCLNT_STREAMOPTIONS_RAW) {
            lost.push("the raw signal path");
        }

        lost
    }

    /// Every way livemix will try to open one endpoint, in the order they are
    /// worth having.
    fn all(raw: bool, quantum: Option<u32>, loopback: bool, retune: Retune) -> Vec<Self> {
        // **Raw wherever the endpoint said it would take one.** livemix is the
        // mixer, so the vendor's own signal processing sitting in front of it is
        // both latency and a signal somebody else decided the shape of. It is
        // asked for only where `RawProcessingSupported` said yes: an endpoint
        // that never said so is opened the ordinary way rather than argued with.
        let raw = match raw {
            true => AUDCLNT_STREAMOPTIONS_RAW,
            false => AUDCLNT_STREAMOPTIONS_NONE,
        };

        // A loopback stream is not event driven and cannot be: the event a render
        // endpoint signals is "I need more audio", and a loopback reader has nothing
        // to be asked for. Polled off whatever else woke the thread, which costs
        // nothing since the loop pumps every endpoint anyway.
        let driven = match loopback {
            true => AUDCLNT_STREAMFLAGS_LOOPBACK,
            false => AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        };

        // The engine's own resampler, used when livemix requires a rate the engine
        // will not move to — the only one that keeps the endpoint in shared mode.
        // Where the rate is only a preference, the refusal is answered with the
        // engine's own format and no conversion at all. See [`Rate`].
        let (convert, format) = match retune {
            Retune::Require => (
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                Which::Asked,
            ),
            Retune::Prefer | Retune::No => (0, Which::Engine),
        };

        // **A loopback takes the endpoint's own period and nothing else.**
        // `InitializeSharedAudioStream` has no polled form and a loopback cannot
        // be event driven, so the two cannot be had together — and the period it
        // ends up with is the render side's, which is the one livemix asked for
        // over there anyway.
        let quantum = match (loopback, quantum) {
            (true, _) => Ask::Engine,
            (false, Some(quantum)) => Ask::Wanted(quantum),
            (false, None) => Ask::Low,
        };

        let periods = !loopback;

        let mut attempts = Vec::with_capacity(4);

        // The engine at livemix's rate rather than converting into it. `MATCH_FORMAT`
        // is only honoured while nobody else has the engine elsewhere, answered with
        // `AUDCLNT_E_ENGINE_FORMAT_LOCKED` when they have. Not for a loopback, which
        // does not get to pick the format others write in.
        if retune != Retune::No && !loopback {
            attempts.push(Self {
                options: raw | AUDCLNT_STREAMOPTIONS_MATCH_FORMAT,
                flags: driven,
                quantum,
                periods,
                format: Which::Asked,
            });
        }

        attempts.push(Self {
            options: raw,
            flags: driven | convert,
            quantum,
            periods,
            format,
        });

        // **A period that will not open is not worth losing the endpoint over.**
        // Asking for one is livemix having a preference; carrying the audio is
        // the job.
        if quantum != Ask::Engine {
            attempts.push(Self {
                options: raw,
                flags: driven | convert,
                quantum: Ask::Engine,
                periods,
                format,
            });
        }

        // And neither is a raw stream: raw on every rung above meant an endpoint
        // that took the raw mode and then refused `Initialize` was lost outright
        // where a plain shared stream would have opened. Last of all, since what it
        // buys is the vendor's processing being out of the way.
        if raw != AUDCLNT_STREAMOPTIONS_NONE {
            attempts.push(Self {
                options: AUDCLNT_STREAMOPTIONS_NONE,
                flags: driven | convert,
                quantum: Ask::Engine,
                periods,
                format,
            });
        }

        attempts
    }
}

/// A stream that opened, and what it took.
struct Opened {
    client: Ptr<IAudioClient>,
    period: Option<u32>,
    format: Which,
}

/// Open `endpoint` the first way it will take, and answer the last refusal if it
/// takes none of them.
///
/// # Safety
///
/// `engine` and `asked` must each point at a live `WAVEFORMATEX`, with `cbSize`
/// describing whatever follows it, for the whole of the call. They may be the
/// same header.
unsafe fn open_somehow(
    endpoint: &Endpoint,
    engine: *const WAVEFORMATEX,
    asked: *const WAVEFORMATEX,
    attempts: &[Attempt],
) -> Result<Opened> {
    let mut refused = None;

    for (index, &attempt) in attempts.iter().enumerate() {
        let format = match attempt.format {
            Which::Engine => engine,
            Which::Asked => asked,
        };

        // SAFETY: The caller's promise, which holds for every pass.
        match unsafe { try_open(endpoint, format, attempt) } {
            Ok(opened) => return Ok(opened),
            Err(error) => {
                // Only worth a line while there is somewhere else to go. The
                // last refusal is the answer and is reported as one.
                //
                // **At `info`, and saying what the next rung gives up**, because
                // losing a preference is precisely what the log is for: a
                // microphone that will not take the period the desk asked for
                // runs at the engine's ten milliseconds from here on, and
                // nothing else says so.
                if let Some(next) = attempts.get(index + 1) {
                    tracing::info!(
                        endpoint = %endpoint.name,
                        ?attempt,
                        gave_up = ?attempt.gives_up(next),
                        "Endpoint would not open this way; trying without: {error}"
                    );
                }

                refused = Some(error);
            }
        }
    }

    Err(refused.unwrap_or_else(|| anyhow!("no way of opening {} to try", endpoint.name)))
}

/// Open `endpoint` one particular way, on a client of that attempt's own.
///
/// # Safety
///
/// As [`open_somehow`].
unsafe fn try_open(
    endpoint: &Endpoint,
    format: *const WAVEFORMATEX,
    attempt: Attempt,
) -> Result<Opened> {
    let client = com::activate::<IAudioClient>(&endpoint.device, CLSCTX_ALL)
        .with_context(|| format!("activating an audio client on {}", endpoint.name))?;

    // **Before the periods are asked for, not merely before the stream is
    // opened.** What an endpoint will take is answered per signal-processing
    // mode, and a raw stream's constraints are usually the smallest the driver
    // has — so asking afterwards would be measuring against the wrong mode.
    set_client_properties(&client, attempt.options, endpoint);

    // The period settled on, where a quantum was wanted. `None` leaves the
    // engine's own period, which is what `init` below takes and the only thing
    // it takes.
    //
    // SAFETY: The caller's promise.
    let (_, chosen) = match attempt.periods {
        true => unsafe { shared_period(&client, format, attempt.quantum, endpoint) },
        false => (None, None),
    };

    let initialized = match &chosen {
        // SAFETY: As above. The stream is opened through the newer interface on
        // the same object, so everything after this goes on reaching it through
        // `client`. Always event-driven: this call has no polled form, which is
        // why the flag is not asked about.
        Some((client3, period)) => unsafe {
            com::ok((client3.vtbl().initialize_shared_audio_stream)(
                client3.as_raw(),
                attempt.flags,
                *period,
                format,
                ptr::null(),
            ))
        },
        // SAFETY: As above. `Initialize` copies what it is given, so the format
        // only has to outlive this call.
        None => unsafe {
            com::ok((client.vtbl().init)(
                client.as_raw(),
                AUDCLNT_SHAREMODE_SHARED,
                attempt.flags,
                // The device period. Zero is not "no buffer": in shared,
                // event-driven mode it is the one duration the engine accepts,
                // and naming another is
                // `AUDCLNT_E_BUFDURATION_PERIOD_NOT_EQUAL`.
                0,
                0,
                format,
                ptr::null(),
            ))
        },
    };

    if let Err(error) = initialized {
        // **A locked engine is another application's answer, not a fault.** Both
        // of these say the same thing — somebody else is already running this
        // endpoint's engine, and what livemix asked for is not theirs to give up
        // — and they are the one refusal here that is nothing to do with the
        // endpoint's capabilities. Said plainly, and with the number livemix lost
        // to where it can be had, because the alternative reads in the log as a
        // device that would not take a period it takes perfectly well.
        let locked = match error.code() {
            AUDCLNT_E_ENGINE_PERIODICITY_LOCKED => Some("period"),
            AUDCLNT_E_ENGINE_FORMAT_LOCKED => Some("format"),
            _ => None,
        };

        if let Some(locked) = locked {
            // SAFETY: A live client, whether or not `Initialize` took.
            let running = match &chosen {
                Some((client3, _)) => unsafe { current_period(client3) },
                None => None,
            };

            tracing::info!(
                endpoint = %endpoint.name,
                ?running,
                asked = ?attempt.quantum,
                "Another application is holding this endpoint's engine, so its {locked} is not livemix's to choose"
            );
        }

        return Err(error.into());
    }

    Ok(Opened {
        client,
        period: chosen.map(|(_, period)| period),
        format: attempt.format,
    })
}

/// What the engine is *actually* running an endpoint at, in frames.
///
/// Asked only where something has just said the engine is already running:
/// livemix has then lost a preference to another application, and the number it
/// lost to is the one worth having. `None` from a client that will not say,
/// which is nothing to report on top of the refusal that led here.
///
/// # Safety
///
/// `client3` must be a live client.
unsafe fn current_period(client3: &Ptr<com::IAudioClient3>) -> Option<u32> {
    let mut format: *mut WAVEFORMATEX = ptr::null_mut();
    let mut period = 0;

    // SAFETY: A live client, and two outputs written before success is returned.
    let asked = unsafe {
        com::ok((client3.vtbl().get_current_shared_mode_engine_period)(
            client3.as_raw(),
            &mut format,
            &mut period,
        ))
    };

    // SAFETY: Ours if the call succeeded, and left null if it did not — which is
    // a free `CoTaskMemFree` rather than a case to branch on.
    unsafe {
        CoTaskMemFree(format.cast::<c_void>());
    }

    asked.ok().map(|()| period)
}

/// Say what kind of stream this is going to be, before anything is asked of the
/// endpoint or opened on it.
fn set_client_properties(
    client: &Ptr<IAudioClient>,
    options: AUDCLNT_STREAMOPTIONS,
    endpoint: &Endpoint,
) {
    let client2 = match com::cast::<com::IAudioClient2, _>(client) {
        Ok(client2) => client2,
        Err(error) => {
            tracing::debug!(
                endpoint = %endpoint.name,
                "Endpoint cannot be told what kind of stream this is: {error}"
            );

            return;
        }
    };

    let properties = AudioClientProperties {
        cbSize: size_of::<AudioClientProperties>() as u32,
        bIsOffload: 0,
        // **`Other`, and deliberately not `Media`.** A category picks the
        // signal-processing mode the endpoint runs the stream through, and every
        // mode carries its own packet-size constraints — the movie mode in
        // Microsoft's own driver sample is eight times the default mode's. Other
        // is the default mode, which is where the small periods live, and a desk
        // is not any of the things the other categories describe.
        eCategory: AudioCategory_Other,
        Options: options,
    };

    // SAFETY: A live client that has not been initialized — every caller
    // activates one and comes straight here — and a structure that outlives the
    // call, which is all `SetClientProperties` needs of it.
    let set = unsafe {
        com::ok((client2.vtbl().set_client_properties)(
            client2.as_raw(),
            &properties,
        ))
    };

    match set {
        Ok(()) => {
            if options & AUDCLNT_STREAMOPTIONS_RAW != 0 {
                tracing::debug!(
                    endpoint = %endpoint.name,
                    "Opening raw, with the endpoint's own processing out of the way"
                );
            }
        }
        Err(error) => {
            tracing::debug!(
                endpoint = %endpoint.name,
                options,
                "Endpoint would not take these stream options: {error}"
            );
        }
    }
}

/// Settle on a period to open `endpoint` at, and the interface to open it with.
///
/// `None` where the quantum cannot be asked for at all — a machine older than
/// [`IAudioClient3`], or an endpoint that will not say what it accepts — which
/// is not a failure: the caller opens at the engine's own period, which is what
/// every stream did before a quantum could be asked for.
///
/// **What comes back is what the endpoint will take, not what was asked for.**
/// The period is clamped to the range it answers with and rounded down to a
/// multiple of the fundamental it counts in, because those are the terms of the
/// call: anything else is `AUDCLNT_E_INVALID_DEVICE_PERIOD` and a stream that
/// does not open. Rounded *down* rather than to nearest, so a quantum is never
/// quietly turned into more latency than was asked for — except for
/// [`Ask::Low`], which is a floor livemix picked rather than a size somebody
/// asked for, and so rounds the other way.
///
/// # Safety
///
/// `format` must point at a live `WAVEFORMATEX`, with `cbSize` describing
/// whatever follows it.
unsafe fn shared_period(
    client: &Ptr<IAudioClient>,
    format: *const WAVEFORMATEX,
    quantum: Ask,
    endpoint: &Endpoint,
) -> (Option<Periods>, Option<(Ptr<com::IAudioClient3>, u32)>) {
    let client3 = match com::cast::<com::IAudioClient3, _>(client) {
        Ok(client3) => client3,
        // `E_NOINTERFACE` on anything before Windows 10 1703, which is an answer
        // rather than a fault: that machine runs at the engine's period, as it
        // always has.
        Err(error) => {
            tracing::debug!(
                endpoint = %endpoint.name,
                "Endpoint cannot be asked for a period: {error}"
            );

            return (None, None);
        }
    };

    let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);

    // SAFETY: A live client, the format the caller promised, and four outputs
    // written before success is returned.
    let asked = unsafe {
        com::ok((client3.vtbl().get_shared_mode_engine_period)(
            client3.as_raw(),
            format,
            &mut default,
            &mut fundamental,
            &mut min,
            &mut max,
        ))
    };

    if let Err(error) = asked {
        tracing::debug!(
            endpoint = %endpoint.name,
            "Endpoint would not say what periods it takes: {error}"
        );

        return (None, None);
    }

    // An endpoint that answered with nothing usable has not really answered, so
    // it is not one that can be asked either.
    let Some(periods) = Periods::checked(default, fundamental, min, max) else {
        return (None, None);
    };

    // Asked whatever happens, because the settings page has to say what the
    // choices are before anybody has made one. Whether one is *taken* is the
    // next line.
    let quantum = match quantum {
        Ask::Wanted(quantum) => quantum,
        // SAFETY: The caller promises a live header, and the whole family is
        // `#[repr(packed)]` — hence the unaligned read.
        Ask::Low => {
            let rate = unsafe { ptr::read_unaligned(format).nSamplesPerSec };
            let floor = rate / 1_000 * LOW_LATENCY_MS;

            let period = periods.at_least(floor);

            tracing::debug!(
                endpoint = %endpoint.name,
                floor,
                period,
                "Nobody has asked for a quantum, so taking the lowest worth having"
            );

            return (Some(periods), Some((client3, period)));
        }
        Ask::Engine => return (Some(periods), None),
    };

    let period = periods.fit(quantum);

    if period != quantum {
        tracing::debug!(
            endpoint = %endpoint.name,
            quantum,
            period,
            default,
            fundamental,
            min,
            max,
            "The wanted quantum is not one this endpoint takes; using the nearest it does"
        );
    }

    (Some(periods), Some((client3, period)))
}

/// A copy of `format` at `wanted` Hz, or `None` if it is already there and
/// nothing needs copying.
///
/// Only the rate and what follows from it are touched. Channel count, sample
/// format, channel mask and sub-format GUID are the engine's and are carried
/// across verbatim — the whole point is to change one thing and let the engine
/// convert, not to negotiate a format of livemix's own.
///
/// # Safety
///
/// `format` must point at a live `WAVEFORMATEX`, with `cbSize` describing
/// whatever follows it.
unsafe fn retune(format: *const WAVEFORMATEX, wanted: Option<u32>) -> Option<Vec<u8>> {
    let wanted = wanted?;

    // Read unaligned: the whole family is `#[repr(packed)]`.
    //
    // SAFETY: The caller promises a live header.
    let header = unsafe { ptr::read_unaligned(format) };

    if header.nSamplesPerSec == wanted {
        return None;
    }

    // A block is one frame across every channel, and a frame is the same size at
    // any rate — so this is the one field that carries the change.
    let total = size_of::<WAVEFORMATEX>() + header.cbSize as usize;
    let mut owned = vec![0u8; total];

    // SAFETY: `total` is the header plus exactly what `cbSize` says follows it,
    // and `owned` was just made that long.
    unsafe {
        ptr::copy_nonoverlapping(format.cast::<u8>(), owned.as_mut_ptr(), total);
    }

    let mut patched = header;
    patched.nSamplesPerSec = wanted;
    patched.nAvgBytesPerSec = wanted.saturating_mul(u32::from(header.nBlockAlign));

    // SAFETY: `owned` begins with the header just copied out of `format`, and is
    // written back unaligned for the same reason it was read that way.
    unsafe {
        ptr::write_unaligned(owned.as_mut_ptr().cast::<WAVEFORMATEX>(), patched);
    }

    Some(owned)
}

/// What the engine's mix format amounts to, or `None` for one livemix cannot
/// take.
///
/// **Only 32-bit float is accepted, and that is not a limitation in practice.**
/// The shared-mode engine mixes in float and converts at the edges, so this is
/// what a mix format *is*; anything else means the endpoint is not really in
/// shared mode, and quietly reinterpreting it would be a mixer writing integers
/// where floats were promised.
///
/// # Safety
///
/// `format` must point at a live `WAVEFORMATEX`, with `cbSize` describing
/// whatever follows it.
unsafe fn read_layout(format: *const WAVEFORMATEX) -> Option<Layout> {
    // Read unaligned throughout: the whole family is `#[repr(packed)]`, and the
    // allocator makes no promise this could rely on instead.
    //
    // SAFETY: The caller promises a live header.
    let header = unsafe { ptr::read_unaligned(format) };

    let mut mask = 0;

    let float = match header.wFormatTag as u32 {
        WAVE_FORMAT_IEEE_FLOAT => true,
        WAVE_FORMAT_EXTENSIBLE => {
            // The tag says only that there is more behind the header; which
            // sample format it is lives in the sub-format GUID, and a header too
            // short to hold one is not really extensible.
            if (header.cbSize as usize)
                < size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()
            {
                return None;
            }

            // SAFETY: `cbSize` says the extended fields are there.
            let extended = unsafe { ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>()) };

            // Which speaker each channel is meant for, and the only place it is
            // said: a plain header carries the count and nothing about position.
            mask = extended.dwChannelMask;

            let sub_format = extended.SubFormat;
            com::same_guid(&sub_format, &KSDATAFORMAT_SUBTYPE_IEEE_FLOAT)
        }
        _ => false,
    };

    if !float || header.wBitsPerSample != 32 || header.nSamplesPerSec == 0 {
        return None;
    }

    Some(Layout {
        rate: header.nSamplesPerSec,
        channels: header.nChannels,
        mask,
    })
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Media::Audio::{
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMOPTIONS_MATCH_FORMAT,
        AUDCLNT_STREAMOPTIONS_NONE, AUDCLNT_STREAMOPTIONS_RAW,
    };

    use super::super::com::{Apartment, Threading};
    use super::super::device::{Devices, Flow};
    use super::{Ask, Attempt, Rate, Retune, Stream, Which};

    /// **Every preference livemix has is one an endpoint may refuse**, so what
    /// matters is that the list ends somewhere an endpoint cannot refuse: the
    /// stream it would have carried before any of this could be asked for.
    #[test]
    fn every_ladder_ends_at_the_stream_that_asks_for_nothing() {
        // The ordinary shape: a raw endpoint at a rate livemix wants converted,
        // with nobody having chosen a quantum.
        let full = Attempt::all(true, None, false, Retune::Require);

        assert_eq!(full.len(), 4);

        // The first asks for everything: raw, the engine at livemix's rate, and
        // a period of livemix's picking. No resampler flags, because the whole
        // point of `MATCH_FORMAT` is that there is nothing to resample.
        assert_eq!(
            full[0].options,
            AUDCLNT_STREAMOPTIONS_RAW | AUDCLNT_STREAMOPTIONS_MATCH_FORMAT
        );
        assert_eq!(full[0].flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0);
        assert_eq!(full[0].quantum, Ask::Low);
        assert_eq!(full[0].format, Which::Asked);

        // The second gives up the format and takes the engine's resampler,
        // which is a stream still at the wanted rate.
        assert_eq!(full[1].options, AUDCLNT_STREAMOPTIONS_RAW);
        assert_ne!(full[1].flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0);
        assert_eq!(full[1].quantum, Ask::Low);
        assert_eq!(full[1].format, Which::Asked);

        // The third gives up the period too.
        assert_eq!(full[2].options, AUDCLNT_STREAMOPTIONS_RAW);
        assert_eq!(full[2].quantum, Ask::Engine);

        // **Where the rate is a preference, a refused `MATCH_FORMAT` is the
        // engine's own format and no resampler at all.** This is the endpoint
        // the desk takes its clock from: converting it into the wanted rate
        // would put a resampler on the main output and report the wanted rate
        // as in force when the engine is locked somewhere else.
        let preferred = Attempt::all(true, None, false, Retune::Prefer);

        assert_eq!(preferred.len(), 4);
        assert_eq!(
            preferred[0].options,
            AUDCLNT_STREAMOPTIONS_RAW | AUDCLNT_STREAMOPTIONS_MATCH_FORMAT
        );
        assert_eq!(preferred[0].format, Which::Asked);

        for attempt in &preferred[1..] {
            assert_eq!(attempt.flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0);
            assert_eq!(attempt.format, Which::Engine);
        }

        // **And the last gives up the raw mode**, which is the rung that used to
        // be missing: raw was on every attempt, so an endpoint that took the raw
        // mode and then refused to initialize under its constraints was lost
        // outright where a plain shared stream would have opened.
        let last = full.last().expect("a last attempt");

        assert_eq!(last.options, AUDCLNT_STREAMOPTIONS_NONE);
        assert_eq!(last.quantum, Ask::Engine);

        // Every one of them is event driven, which is not a preference: it is
        // what puts the cycle inside the wait the doorbells are heard on.
        for attempt in &full {
            assert_ne!(attempt.flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0);
        }

        // **A loopback has no preferences at all**, so there is exactly one way
        // to open it and it is the plain one: polled, at the endpoint's own
        // period, and reading whatever other applications are writing.
        // The one exception is the raw mode, which it may still be refused.
        let loopback = Attempt::all(true, Some(128), true, Retune::Require);

        assert_eq!(loopback.len(), 2);
        assert_eq!(loopback[0].quantum, Ask::Engine);
        assert!(!loopback[0].periods);
        assert_eq!(loopback[0].flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0);
        assert_ne!(loopback[0].flags & AUDCLNT_STREAMFLAGS_LOOPBACK, 0);
        assert_eq!(loopback[0].options & AUDCLNT_STREAMOPTIONS_MATCH_FORMAT, 0);
        assert_eq!(loopback[1].options, AUDCLNT_STREAMOPTIONS_NONE);
        assert_ne!(loopback[1].flags & AUDCLNT_STREAMFLAGS_LOOPBACK, 0);

        // An endpoint that never said it takes a raw stream has no raw attempt
        // to drop, so nothing is appended for it to give up.
        assert_eq!(Attempt::all(false, None, true, Retune::Require).len(), 1);

        // An endpoint that never said it takes a raw stream is not asked for
        // one, and one already at the wanted rate has no format to match.
        let plain = Attempt::all(false, Some(256), false, Retune::No);

        assert_eq!(plain.len(), 2);
        assert_eq!(plain[0].options, 0);
        assert_eq!(plain[0].quantum, Ask::Wanted(256));
        assert_eq!(plain[0].flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0);
        assert_eq!(plain[0].format, Which::Engine);
        assert_eq!(plain[1].quantum, Ask::Engine);
    }

    /// **`IAudioClient` has twelve slots, and a wrong one is a crash on the audio
    /// thread.** It is the largest hand-written vtable in this backend and by
    /// some way the most dangerous, so it is exercised against a real endpoint:
    /// `get_mix_format`, `init`, `set_event_handle` and `get_buffer_size` are
    /// four different offsets into it, and all four are reached below.
    #[test]
    fn a_default_endpoint_opens_at_a_format_the_mixer_can_take() {
        let _apartment = Apartment::enter(Threading::Multi).expect("a multithreaded apartment");
        let devices = Devices::new().expect("a device enumerator");

        for flow in [Flow::Render, Flow::Capture] {
            let Ok(endpoint) = devices.default(flow) else {
                continue;
            };

            let stream = Stream::open(&endpoint, Rate::Engine, None, false)
                .expect("a shared stream on the default endpoint");

            // A rate of zero would mean `read_layout` accepted a header it never
            // read, which is exactly what a mis-ordered vtable looks like from
            // out here.
            assert!(stream.layout().rate > 0, "{flow:?} opened at no rate");
            assert!(
                stream.layout().channels > 0,
                "{flow:?} opened with no channels"
            );
            assert!(stream.frames() > 0, "{flow:?} opened with no buffer");
        }
    }
}
