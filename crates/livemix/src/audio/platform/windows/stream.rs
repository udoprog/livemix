//! One endpoint, opened and running.

use std::ffi::c_void;
use std::ptr;
use std::slice;

use anyhow::{Context, Result, anyhow, bail};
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
        let handle = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };

        if handle.is_null() {
            bail!(std::io::Error::last_os_error());
        }

        Ok(Self { handle })
    }
}

impl Drop for Event {
    fn drop(&mut self) {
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

        unsafe {
            com::ok((client.vtbl().get_mix_format)(client.as_raw(), &mut format))
                .context("asking the endpoint what the engine is mixing at")?;
        }

        let layout = unsafe { read_layout(format) };

        let (periods, _) = unsafe { shared_period(&client, format, Ask::Low, endpoint) };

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

        unsafe {
            com::ok((probe.vtbl().get_mix_format)(probe.as_raw(), &mut format))
                .context("asking the endpoint what the engine is mixing at")?;
        }

        drop(probe);

        let converted = unsafe { retune(format, rate.wanted()) };

        let asked = match &converted {
            Some(owned) => owned.as_ptr().cast::<WAVEFORMATEX>(),
            None => format.cast_const(),
        };

        let layouts = unsafe { (read_layout(format), read_layout(asked)) };

        let retune = match (converted.is_some(), rate) {
            (false, _) | (_, Rate::Engine) => Retune::No,
            (true, Rate::Prefer(_)) => Retune::Prefer,
            (true, Rate::Require(_)) => Retune::Require,
        };

        let attempts = Attempt::all(endpoint.raw, quantum, loopback, retune);

        let opened = unsafe { open_somehow(endpoint, format, asked, &attempts) };

        unsafe {
            CoTaskMemFree(format.cast::<c_void>());
        }

        let Opened {
            client,
            period,
            format: which,
        } = opened.with_context(|| format!("opening a shared stream on {}", endpoint.name))?;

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

        let event = match loopback {
            true => None,
            false => {
                let event = Event::new().with_context(|| {
                    format!("making the event {} is waited on with", endpoint.name)
                })?;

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

        unsafe {
            com::ok((client.vtbl().get_buffer_size)(
                client.as_raw(),
                &mut frames,
            ))
            .context("asking the endpoint how much it holds")?;
        }

        let service = match (endpoint.flow, loopback) {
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
        if self.running {
            return Ok(());
        }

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

        unsafe {
            com::ok((self.client.vtbl().get_device_period)(
                self.client.as_raw(),
                &mut default,
                &mut minimum,
            ))
            .context("asking the endpoint what its period is")?;
        }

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

            if flags & (AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY as u32) != 0 {
                match self.captured {
                    true => discontinuities += 1,
                    false => self.captured = true,
                }
            } else {
                self.captured = true;
            }

            if frames > 0 && !data.is_null() {
                let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT as u32) != 0;

                let samples = unsafe {
                    slice::from_raw_parts(
                        data.cast::<f32>(),
                        (frames as usize).saturating_mul(channels),
                    )
                };

                visit(samples, silent);
            }

            unsafe {
                com::ok((service.vtbl().release_buffer)(service.as_raw(), frames))
                    .context("giving a capture block back")?;
            }
        }

        Ok(discontinuities)
    }

    /// How much room a render endpoint has, and how much it is still holding.
    pub(super) fn room(&self) -> Result<Room> {
        if !matches!(self.service, Service::Render(..)) {
            return Ok(Room {
                space: 0,
                padding: 0,
            });
        }

        let mut padding = 0;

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

        unsafe {
            com::ok((service.vtbl().get_buffer)(
                service.as_raw(),
                frames,
                &mut data,
            ))
            .context("taking room on a render endpoint")?;
        }

        if !data.is_null() {
            let samples = unsafe {
                slice::from_raw_parts_mut(
                    data.cast::<f32>(),
                    (frames as usize).saturating_mul(channels),
                )
            };

            fill(samples);
        }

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
        let raw = match raw {
            true => AUDCLNT_STREAMOPTIONS_RAW,
            false => AUDCLNT_STREAMOPTIONS_NONE,
        };

        let driven = match loopback {
            true => AUDCLNT_STREAMFLAGS_LOOPBACK,
            false => AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        };

        let (convert, format) = match retune {
            Retune::Require => (
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                Which::Asked,
            ),
            Retune::Prefer | Retune::No => (0, Which::Engine),
        };

        let quantum = match (loopback, quantum) {
            (true, _) => Ask::Engine,
            (false, Some(quantum)) => Ask::Wanted(quantum),
            (false, None) => Ask::Low,
        };

        let periods = !loopback;

        let mut attempts = Vec::with_capacity(4);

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

        if quantum != Ask::Engine {
            attempts.push(Self {
                options: raw,
                flags: driven | convert,
                quantum: Ask::Engine,
                periods,
                format,
            });
        }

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

        match unsafe { try_open(endpoint, format, attempt) } {
            Ok(opened) => return Ok(opened),
            Err(error) => {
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
unsafe fn try_open(
    endpoint: &Endpoint,
    format: *const WAVEFORMATEX,
    attempt: Attempt,
) -> Result<Opened> {
    let client = com::activate::<IAudioClient>(&endpoint.device, CLSCTX_ALL)
        .with_context(|| format!("activating an audio client on {}", endpoint.name))?;

    set_client_properties(&client, attempt.options, endpoint);

    let (_, chosen) = match attempt.periods {
        true => unsafe { shared_period(&client, format, attempt.quantum, endpoint) },
        false => (None, None),
    };

    let initialized = match &chosen {
        Some((client3, period)) => unsafe {
            com::ok((client3.vtbl().initialize_shared_audio_stream)(
                client3.as_raw(),
                attempt.flags,
                *period,
                format,
                ptr::null(),
            ))
        },
        None => unsafe {
            com::ok((client.vtbl().init)(
                client.as_raw(),
                AUDCLNT_SHAREMODE_SHARED,
                attempt.flags,
                0,
                0,
                format,
                ptr::null(),
            ))
        },
    };

    if let Err(error) = initialized {
        let locked = match error.code() {
            AUDCLNT_E_ENGINE_PERIODICITY_LOCKED => Some("period"),
            AUDCLNT_E_ENGINE_FORMAT_LOCKED => Some("format"),
            _ => None,
        };

        if let Some(locked) = locked {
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
unsafe fn current_period(client3: &Ptr<com::IAudioClient3>) -> Option<u32> {
    let mut format: *mut WAVEFORMATEX = ptr::null_mut();
    let mut period = 0;

    let asked = unsafe {
        com::ok((client3.vtbl().get_current_shared_mode_engine_period)(
            client3.as_raw(),
            &mut format,
            &mut period,
        ))
    };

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
        eCategory: AudioCategory_Other,
        Options: options,
    };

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
unsafe fn shared_period(
    client: &Ptr<IAudioClient>,
    format: *const WAVEFORMATEX,
    quantum: Ask,
    endpoint: &Endpoint,
) -> (Option<Periods>, Option<(Ptr<com::IAudioClient3>, u32)>) {
    let client3 = match com::cast::<com::IAudioClient3, _>(client) {
        Ok(client3) => client3,
        Err(error) => {
            tracing::debug!(
                endpoint = %endpoint.name,
                "Endpoint cannot be asked for a period: {error}"
            );

            return (None, None);
        }
    };

    let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);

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

    let Some(periods) = Periods::checked(default, fundamental, min, max) else {
        return (None, None);
    };

    let quantum = match quantum {
        Ask::Wanted(quantum) => quantum,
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
unsafe fn retune(format: *const WAVEFORMATEX, wanted: Option<u32>) -> Option<Vec<u8>> {
    let wanted = wanted?;

    let header = unsafe { ptr::read_unaligned(format) };

    if header.nSamplesPerSec == wanted {
        return None;
    }

    let total = size_of::<WAVEFORMATEX>() + header.cbSize as usize;
    let mut owned = vec![0u8; total];

    unsafe {
        ptr::copy_nonoverlapping(format.cast::<u8>(), owned.as_mut_ptr(), total);
    }

    let mut patched = header;
    patched.nSamplesPerSec = wanted;
    patched.nAvgBytesPerSec = wanted.saturating_mul(u32::from(header.nBlockAlign));

    unsafe {
        ptr::write_unaligned(owned.as_mut_ptr().cast::<WAVEFORMATEX>(), patched);
    }

    Some(owned)
}

/// What the engine's mix format amounts to, or `None` for one livemix cannot
/// take.
unsafe fn read_layout(format: *const WAVEFORMATEX) -> Option<Layout> {
    let header = unsafe { ptr::read_unaligned(format) };

    let mut mask = 0;

    let float = match header.wFormatTag as u32 {
        WAVE_FORMAT_IEEE_FLOAT => true,
        WAVE_FORMAT_EXTENSIBLE => {
            if (header.cbSize as usize)
                < size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()
            {
                return None;
            }

            let extended = unsafe { ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>()) };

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
        let full = Attempt::all(true, None, false, Retune::Require);

        assert_eq!(full.len(), 4);

        assert_eq!(
            full[0].options,
            AUDCLNT_STREAMOPTIONS_RAW | AUDCLNT_STREAMOPTIONS_MATCH_FORMAT
        );
        assert_eq!(full[0].flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0);
        assert_eq!(full[0].quantum, Ask::Low);
        assert_eq!(full[0].format, Which::Asked);

        assert_eq!(full[1].options, AUDCLNT_STREAMOPTIONS_RAW);
        assert_ne!(full[1].flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0);
        assert_eq!(full[1].quantum, Ask::Low);
        assert_eq!(full[1].format, Which::Asked);

        assert_eq!(full[2].options, AUDCLNT_STREAMOPTIONS_RAW);
        assert_eq!(full[2].quantum, Ask::Engine);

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

        let last = full.last().expect("a last attempt");

        assert_eq!(last.options, AUDCLNT_STREAMOPTIONS_NONE);
        assert_eq!(last.quantum, Ask::Engine);

        for attempt in &full {
            assert_ne!(attempt.flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0);
        }

        let loopback = Attempt::all(true, Some(128), true, Retune::Require);

        assert_eq!(loopback.len(), 2);
        assert_eq!(loopback[0].quantum, Ask::Engine);
        assert!(!loopback[0].periods);
        assert_eq!(loopback[0].flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0);
        assert_ne!(loopback[0].flags & AUDCLNT_STREAMFLAGS_LOOPBACK, 0);
        assert_eq!(loopback[0].options & AUDCLNT_STREAMOPTIONS_MATCH_FORMAT, 0);
        assert_eq!(loopback[1].options, AUDCLNT_STREAMOPTIONS_NONE);
        assert_ne!(loopback[1].flags & AUDCLNT_STREAMFLAGS_LOOPBACK, 0);

        assert_eq!(Attempt::all(false, None, true, Retune::Require).len(), 1);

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

            assert!(stream.layout().rate > 0, "{flow:?} opened at no rate");
            assert!(
                stream.layout().channels > 0,
                "{flow:?} opened with no channels"
            );
            assert!(stream.frames() > 0, "{flow:?} opened with no buffer");
        }
    }
}
