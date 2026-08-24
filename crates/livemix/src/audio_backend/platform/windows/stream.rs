//! One endpoint, opened and running.
//!
//! **Shared mode, event driven.** Those two choices are most of what this file
//! is, and both are deliberate.
//!
//! *Shared* because exclusive mode takes the device away from everything else on
//! the machine. A mixer whose whole purpose is to sit between the desktop's audio
//! and its outputs cannot be the thing that silences the desktop, and the price —
//! the engine resamples and mixes livemix in with everyone else, at its rate and
//! not livemix's — is the price of being a citizen rather than the only tenant.
//!
//! *Event driven* because the alternative is polling `GetCurrentPadding` on a
//! timer, and a mixer that keeps its own time on a general-purpose scheduler is a
//! mixer that glitches whenever the machine is busy. With an event handle the
//! device says when the next block is due, and — because it says so through a
//! handle — that wait can be the same `WaitForMultipleObjects` the doorbells are
//! heard on. See [`crate::wake`], which exists so those two can be one wait.

use std::ffi::c_void;
use std::ptr;
use std::slice;

use anyhow::{Context, Result, bail};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE,
};
use windows_sys::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows_sys::Win32::Media::Multimedia::{
    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
};
use windows_sys::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows_sys::Win32::System::Threading::CreateEventW;

use super::com::{self, IAudioCaptureClient, IAudioClient, IAudioRenderClient, Ptr};
use super::device::{Endpoint, Flow};

/// What the engine settled on for one endpoint.
///
/// **Not negotiated, reported.** In shared mode the mix format is the engine's,
/// and asking for anything else is answered with the same format again. What
/// livemix does with a rate it did not pick is the mixer's problem, exactly as it
/// is when PipeWire picks one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) rate: u32,
    pub(super) channels: u16,
    /// Which speaker positions the channels stand for, as a `SPEAKER_*` mask.
    /// Zero when the header was too plain to say, which is what
    /// [`channels`](super::publish::channels) falls back on the count for.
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

/// An endpoint that has been opened and is ready to be started.
///
/// **Field order is drop order, and here it matters.** The device signals the
/// event for as long as the stream is running, so the client has to be let go of
/// before the handle is closed: a handle given back while the engine still holds
/// it is a number that gets reused, and then somebody else's wait is woken by
/// livemix's soundcard.
pub(super) struct Stream {
    client: Ptr<IAudioClient>,
    service: Service,
    event: Event,
    layout: Layout,
    /// How many frames the endpoint's buffer holds, which is not how many a cycle
    /// carries: the engine keeps a whole buffer and wakes livemix once per device
    /// period.
    frames: u32,
    /// Whether [`Stream::start`] was reached, so dropping a stream that never
    /// began does not ask the device to stop something it never started.
    running: bool,
}

impl Stream {
    /// Open an endpoint in shared mode and wire its event handle up.
    ///
    /// Nothing is started here. A stream that is running is one the device is
    /// signalling, and the backend's wait has to be built before that begins or
    /// the first few events are ones nobody is listening for.
    /// What the engine is mixing an endpoint at, without opening it.
    ///
    /// **Activating is not initializing.** This takes an `IAudioClient` and asks
    /// it one question; it never calls `Initialize`, so nothing is reserved,
    /// nothing is started, and an endpoint another process holds exclusively
    /// still answers. That is what makes it safe to call for every endpoint on
    /// the machine just to find out how many channels to publish.
    pub(super) fn layout_of(endpoint: &Endpoint) -> Result<Layout> {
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

        // SAFETY: Ours since `get_mix_format` returned, and read out above.
        unsafe {
            CoTaskMemFree(format.cast::<c_void>());
        }

        layout.with_context(|| {
            format!(
                "{} is mixing at something other than 32-bit float",
                endpoint.name
            )
        })
    }

    /// Open `endpoint`, asking for `wanted` Hz if it is not what the engine is
    /// already mixing at.
    ///
    /// **Rate conversion is the engine's job, not livemix's.** A capture endpoint
    /// at 44.1k beside a render endpoint at 48k is not an exotic setup — it is
    /// what a stock desktop with a line-in and a pair of speakers reports — so a
    /// mixer that refused one of them would have no input on an ordinary machine.
    /// `AUTOCONVERTPCM` puts a resampler in the engine's own path, which is both
    /// better than one written here and the only one that keeps the endpoint in
    /// shared mode.
    pub(super) fn open(endpoint: &Endpoint, wanted: Option<u32>) -> Result<Self> {
        let client = com::activate::<IAudioClient>(&endpoint.device, CLSCTX_ALL)
            .with_context(|| format!("activating an audio client on {}", endpoint.name))?;

        let mut format: *mut WAVEFORMATEX = ptr::null_mut();

        // SAFETY: A live client, and an output written before success is
        // returned.
        unsafe {
            com::ok((client.vtbl().get_mix_format)(client.as_raw(), &mut format))
                .context("asking the endpoint what the engine is mixing at")?;
        }

        // A copy of the mix format with the rate changed, when one is wanted that
        // the engine is not already at. Held here so it outlives the call below,
        // which is all `Initialize` needs of it.
        //
        // SAFETY: `get_mix_format` succeeded, so this points at a live
        // `WAVEFORMATEX` whose `cbSize` says how much more follows it.
        let converted = unsafe { retune(format, wanted) };

        let (asked, flags) = match &converted {
            Some(owned) => (
                owned.as_ptr().cast::<WAVEFORMATEX>(),
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            ),
            None => (format.cast_const(), AUDCLNT_STREAMFLAGS_EVENTCALLBACK),
        };

        // Read from whichever format is actually being asked for, before anything
        // below can fail: the engine allocated the mix format with the task
        // allocator and handed it over, so every path out of here owes it back.
        //
        // SAFETY: Either the engine's own header or the copy just made from it.
        let layout = unsafe { read_layout(asked) };

        // SAFETY: As above. `Initialize` copies what it is given, so the format
        // only has to outlive this call.
        let initialized = unsafe {
            com::ok((client.vtbl().init)(
                client.as_raw(),
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                // The device period. Zero is not "no buffer": in shared,
                // event-driven mode it is the one duration the engine accepts,
                // and naming another is `AUDCLNT_E_BUFDURATION_PERIOD_NOT_EQUAL`.
                0,
                0,
                asked,
                ptr::null(),
            ))
        };

        // SAFETY: Ours since `get_mix_format` returned, and read out above.
        unsafe {
            CoTaskMemFree(format.cast::<c_void>());
        }

        initialized.with_context(|| format!("opening a shared stream on {}", endpoint.name))?;

        let layout = layout.with_context(|| {
            format!(
                "{} is mixing at something other than 32-bit float",
                endpoint.name
            )
        })?;

        let event = Event::new()
            .with_context(|| format!("making the event {} is waited on with", endpoint.name))?;

        // SAFETY: A live, initialized client, and a handle that outlives it —
        // see the field order above.
        unsafe {
            com::ok((client.vtbl().set_event_handle)(
                client.as_raw(),
                event.handle,
            ))
            .context("handing the endpoint the event it is to signal")?;
        }

        let mut frames = 0;

        // SAFETY: As above; an output written before success is returned.
        unsafe {
            com::ok((client.vtbl().get_buffer_size)(
                client.as_raw(),
                &mut frames,
            ))
            .context("asking the endpoint how much it holds")?;
        }

        let service = match endpoint.flow {
            // Backwards on purpose, and it is the same inversion as everywhere
            // else here: a *render* endpoint is one audio is played into, so
            // livemix writes it; a capture endpoint is one livemix reads.
            Flow::Render => Service::Render(
                com::service::<IAudioRenderClient>(&client)
                    .context("taking the render half of the stream")?,
            ),
            Flow::Capture => Service::Capture(
                com::service::<IAudioCaptureClient>(&client)
                    .context("taking the capture half of the stream")?,
            ),
        };

        tracing::debug!(
            endpoint = %endpoint.name,
            rate = layout.rate,
            channels = layout.channels,
            frames,
            "Opened a shared stream"
        );

        Ok(Self {
            client,
            service,
            event,
            layout,
            frames,
            running: false,
        })
    }

    /// The handle the backend's wait is built over.
    #[inline]
    pub(super) fn event(&self) -> HANDLE {
        self.event.handle
    }

    #[inline]
    pub(super) fn layout(&self) -> Layout {
        self.layout
    }

    /// How many frames the endpoint holds, which is not how many a cycle moves:
    /// see [`Stream::period`] for that.
    ///
    /// `allow` rather than `expect`, and only because the tests below are what
    /// read it: an expectation would be fulfilled in a plain build and
    /// unfulfilled in a test one, which is a warning either way round.
    #[allow(dead_code, reason = "read by the tests below")]
    #[inline]
    pub(super) fn frames(&self) -> u32 {
        self.frames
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
    ///
    /// The device period rather than the buffer size: the buffer is what the
    /// endpoint holds, the period is what one event is worth, and it is the
    /// period that the mixer's block is squared against.
    pub(super) fn period(&self) -> Result<u32> {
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

    /// Hand over every packet the endpoint has ready, interleaved.
    ///
    /// Drained to empty rather than one packet per wake: an event says a block
    /// is due, not that only one is waiting, and a wake that took one packet
    /// while another sat behind it would fall a period further behind on every
    /// cycle.
    pub(super) fn capture(&mut self, mut visit: impl FnMut(&[f32], bool)) -> Result<()> {
        let Service::Capture(service) = &self.service else {
            return Ok(());
        };

        let channels = usize::from(self.layout.channels);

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

        Ok(())
    }

    /// How many frames the endpoint has room for right now.
    pub(super) fn space(&self) -> Result<u32> {
        // A capture endpoint has no room to write into, and asking is a
        // question about the wrong half of the stream.
        if !matches!(self.service, Service::Render(..)) {
            return Ok(0);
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

        Ok(self.frames.saturating_sub(padding))
    }

    /// Take `frames` frames of room on a render endpoint and fill them.
    ///
    /// `fill` is handed exactly `frames * channels` samples, interleaved, and
    /// whatever it does not write is whatever the engine last left there — so it
    /// must write all of it.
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
    use super::super::com::{Apartment, Threading};
    use super::super::device::{Devices, Flow};
    use super::Stream;

    /// **`IAudioClient` has twelve slots, and a wrong one is a crash on the audio
    /// thread.** It is the largest hand-written vtable in this backend and by
    /// some way the most dangerous, so it is exercised against a real endpoint:
    /// `get_mix_format`, `init`, `set_event_handle` and `get_buffer_size` are
    /// four different offsets into it, and all four are reached below.
    ///
    /// Skipped rather than failed on a machine with no default endpoint. A build
    /// server with no sound card is a real thing, and what is under test is the
    /// calling.
    #[test]
    fn a_default_endpoint_opens_at_a_format_the_mixer_can_take() {
        let _apartment = Apartment::enter(Threading::Multi).expect("a multithreaded apartment");
        let devices = Devices::new().expect("a device enumerator");

        for flow in [Flow::Render, Flow::Capture] {
            let Ok(endpoint) = devices.default(flow) else {
                continue;
            };

            let stream =
                Stream::open(&endpoint, None).expect("a shared stream on the default endpoint");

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
