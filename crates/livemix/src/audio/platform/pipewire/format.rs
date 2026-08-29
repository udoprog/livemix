//! What livemix tells the graph it carries, and what it accepts back.

use std::borrow::Cow;
use std::mem;

use anyhow::Result;
use api::{Kind, Signal};
use client::{Direction, Port, Stream};
use pod::{ChoiceType, Id, Type};
use protocol::ffi;
use protocol::{id, object, param};

use crate::SharedClient;
use crate::mixer::Format;
use crate::shared::ClockSettings;

pub(super) const WANTED_BUFFER_SAMPLES: u32 = 128;
pub(super) const WANTED_DEFAULT_RATE: u32 = 48000;
/// The largest quantum livemix is prepared to run, matching PipeWire's default
/// `clock.quantum-limit`. Buffer sizes are advertised against this so a
/// negotiated buffer always holds a whole cycle.
pub(super) const QUANTUM_LIMIT: u32 = crate::MAX_BLOCK_FRAMES as u32;
/// How many bytes of sequence a MIDI port advertises room for per cycle.
///
/// **It has to cover the largest single message the mixer will accept**, which
/// is what the assertion below holds it to. At 4096 against a mixer that took
/// messages up to `EVENT_BYTES`, anything between the two was accepted and then
/// could never be published: `publish_events` builds the sequence in a fixed
/// scratch this size, the one oversized message at the head fails to fit, the
/// run stops there, and `Events::commit` carries the whole lot to the next
/// cycle -- which does the same thing forever. So the port publishes an empty
/// sequence every cycle, every message queued behind the stuck one waits with
/// it, and nothing is *dropped*, so `output_events_dropped` never moves either.
/// A head-of-line block that reports itself as perfect health.
///
/// `Events::push` already means to refuse what can never be sent -- "a message
/// nothing could ever carry is dropped here rather than at the buffer that
/// could not hold it" -- and was simply measuring against the wrong buffer.
/// Sizing this one above the mixer's ceiling is what makes that comment true,
/// and it leaves the spill for what the spill is for: many small messages in a
/// cycle, where the tail waiting is right.
pub(super) const CONTROL_BUFFER_BYTES: u32 = 20480;

// Sized against the mixer's per-message ceiling plus the framing a sequence puts
// around it: a `SPA_TYPE_Sequence` header and, per message, a control header and
// a bytes pod. The slack is deliberate -- the exact framing is the pod crate's
// business and this only has to be comfortably larger than it, in the way
// `MAX_BLOCK_FRAMES` is asserted against the wire contract rather than derived
// from it.
const _: () = assert!(CONTROL_BUFFER_BYTES as usize >= crate::mixer::EVENT_BYTES + 1024);

/// The processing latency livemix adds, in quanta.
pub(super) const PROCESS_LATENCY_QUANTUM: f32 = 1.0;

/// The property that says a node in the graph is one of livemix's, and which
/// port it stands for.
pub(super) const LIVEMIX_PORT: &str = "livemix.port";

/// One layout of audio, written into whichever object asked for it.
pub(super) fn write_audio_format<W, P>(
    obj: &mut pod::builder::ObjectBuilder<W, P>,
    format: id::AudioFormat,
    rate: u32,
    channels: usize,
) -> Result<(), pod::Error>
where
    W: pod::Writer,
    P: pod::BuildPod,
{
    obj.property(id::Format::MEDIA_TYPE)
        .write(id::MediaType::AUDIO)?;
    obj.property(id::Format::MEDIA_SUB_TYPE)
        .write(id::MediaSubType::RAW)?;
    obj.property(id::Format::AUDIO_FORMAT).write(format)?;
    obj.property(id::Format::AUDIO_RATE).write(rate as i32)?;
    obj.property(id::Format::AUDIO_CHANNELS)
        .write(channels as i32)?;

    // A map holding a channel nobody can name is refused whole
    // (`channel_map_valid` in pipewire-pulse), which takes the device off every
    // list rather than merely mislabelling a channel — so a layout livemix has
    // no word for is described as the mono it behaves like.
    obj.property(id::Format::AUDIO_POSITION)
        .write_array(Type::ID, |array| {
            for channel in 0..channels {
                array.write(Id(match (channels, channel) {
                    (1, _) => id::AudioChannel::MONO,
                    (_, 0) => id::AudioChannel::FL,
                    (_, 1) => id::AudioChannel::FR,
                    _ => id::AudioChannel::NA,
                }))?;
            }

            Ok(())
        })?;

    Ok(())
}

/// The name a negotiated sample format is reported under, or `None` for one
/// livemix would not have accepted anyway.
pub(super) fn format_name(format: id::AudioFormat) -> Option<&'static str> {
    match format {
        id::AudioFormat::F32P => Some("F32P"),
        id::AudioFormat::F32 => Some("F32"),
        _ => None,
    }
}

/// Publish what the daemon says about the graph clock, and whether it can be
/// told otherwise.
pub(super) fn publish_graph_clock(client: &SharedClient, stream: &Stream) {
    let settings = *stream.graph_settings();
    let writable = stream.can_force_graph_quantum();

    tracing::debug!(?settings, writable, "Graph clock settings");

    client.shared().update_graph_clock(|clock| {
        // Copied across field by field rather than held as the client crate's
        // own type. What shared state carries is livemix's, and a backend that
        // put its stack's struct there would be one every other backend had to
        // fill in. See [`ClockSettings`].
        clock.settings = ClockSettings {
            rate: settings.rate,
            force_rate: settings.force_rate,
            quantum: settings.quantum,
            force_quantum: settings.force_quantum,
            min_quantum: settings.min_quantum,
            max_quantum: settings.max_quantum,
            quantum_limit: settings.quantum_limit,
        };
        clock.writable = writable;
    });
}

/// Bring the graph to the quantum and rate livemix wants, if it is set to insist
/// on them.
pub(super) fn enforce_quantum(client: &SharedClient, stream: &mut Stream) -> Result<()> {
    let config = client.shared().graph_config();

    if !config.enforce {
        return Ok(());
    }

    if stream.graph_settings().forced_quantum() != config.quantum
        && !stream.force_graph_quantum(config.quantum)?
    {
        // Nothing to write to yet. The settings object arrives shortly after
        // connecting and brings its own event, which comes back through here.
        tracing::debug!(
            wanted = ?config.quantum,
            "Graph settings not available to enforce a quantum"
        );
    }

    if stream.graph_settings().forced_rate() != config.rate
        && !stream.force_graph_rate(config.rate)?
    {
        tracing::debug!(
            wanted = ?config.rate,
            "Graph settings not available to enforce a rate"
        );
    }

    Ok(())
}

/// Narrow a negotiated PipeWire format down to what the mixer needs, or `None`
/// if it is not something we can process.
pub(super) fn audio_format(f: &object::AudioFormat) -> Option<Format> {
    if f.channels != 1
        || !matches!(f.format, id::AudioFormat::F32P | id::AudioFormat::F32)
        || f.rate == 0
    {
        return None;
    }

    Some(Format::Audio { rate: f.rate })
}

/// What livemix tells the graph a MIDI port carries.
pub(super) fn write_control_format<W, P>(
    obj: &mut pod::builder::ObjectBuilder<W, P>,
) -> Result<(), pod::Error>
where
    W: pod::Writer,
    P: pod::BuildPod,
{
    obj.property(id::Format::MEDIA_TYPE)
        .write(id::MediaType::APPLICATION)?;
    obj.property(id::Format::MEDIA_SUB_TYPE)
        .write(id::MediaSubType::CONTROL)?;
    Ok(())
}

/// Accept a negotiated control format, which is to say: notice that there is
/// one.
pub(super) fn control_format() -> Option<Format> {
    Some(Format::Midi)
}

/// The PipeWire `port.name` and `audio.channel` for one channel of a livemix
/// port.
pub(super) fn channel_props(
    name: &str,
    channel: api::Channel,
    kind: Kind,
    signal: Signal,
    index: usize,
) -> (String, Option<Cow<'static, str>>) {
    if signal.is_midi() {
        return (name.to_owned(), None);
    }

    if !kind.is_stereo() {
        return (name.to_owned(), Some(channel.as_prop_value()));
    }

    match index {
        0 => (format!("{name}_FL"), Some(Cow::Borrowed("FL"))),
        _ => (format!("{name}_FR"), Some(Cow::Borrowed("FR"))),
    }
}

/// The `format.dsp` a port publishes, which is what tells a patchbay what it is
/// looking at before any format has been negotiated.
pub(super) fn format_dsp(signal: Signal) -> &'static str {
    match signal {
        Signal::Audio => "32 bit float mono audio",
        Signal::Midi => "8 bit raw midi",
    }
}

pub(super) fn add_port_params(port: &mut Port, rate: u32, signal: Signal) -> Result<()> {
    port.params.clear();

    let mut pod = pod::array();

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::FORMAT,
        id::Param::ENUM_FORMAT,
        |obj| {
            if signal.is_midi() {
                return write_control_format(obj);
            }

            obj.property(id::Format::MEDIA_TYPE)
                .write(id::MediaType::AUDIO)?;
            obj.property(id::Format::MEDIA_SUB_TYPE)
                .write(id::MediaSubType::DSP)?;
            obj.property(id::Format::AUDIO_FORMAT).write_choice(
                ChoiceType::ENUM,
                Type::ID,
                |choice| {
                    choice.write((
                        id::AudioFormat::F32,
                        id::AudioFormat::F32,
                        id::AudioFormat::F32P,
                    ))
                },
            )?;
            obj.property(id::Format::AUDIO_CHANNELS).write(1)?;
            // A single rate, the graph clock's, not a range: livemix has no inline
            // resampler. A range including a source's native rate lets PipeWire link
            // it without one, and livemix then starves by the rate ratio. Pinning
            // puts the resampler on the source side instead.
            obj.property(id::Format::AUDIO_RATE).write(rate as i32)?;
            Ok(())
        },
    )?)?;

    port.params.push(pod.clear_mut().embed(param::Meta {
        ty: id::Meta::HEADER,
        size: mem::size_of::<ffi::MetaHeader>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::BUFFERS,
        size: mem::size_of::<ffi::IoBuffers>(),
    })?)?;

    // Every port offers an async (double-slot) buffer area alongside the plain
    // one, so PipeWire can hand buffers over a cycle boundary in both
    // directions: livemix reads what a producer completed last cycle, and a
    // consumer reads what livemix completed last cycle.
    //
    // This must not be restricted to input ports. PipeWire only sets
    // `PW_IMPL_PORT_FLAG_ASYNC` on a port that enumerates `SPA_IO_AsyncBuffers`
    // here (`check_param_io` in pipewire's `impl-port.c`), and a link is async
    // only when *both* of its ports carry that flag (`impl-link.c`).
    // Advertising it on inputs alone therefore leaves every livemix->sink link
    // synchronous no matter what `node.async` says, which forces the sink to
    // consume within the same cycle livemix produced. PipeWire's own comment on
    // that path spells out that same-cycle handover is only safe when the peer
    // has *reliable* scheduling; a bluetooth sink does not, and crackles.
    // `pipewire-jack` advertises both areas on every port with no direction
    // check.
    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::ASYNC_BUFFERS,
        size: mem::size_of::<ffi::IoAsyncBuffers>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::CLOCK,
        size: mem::size_of::<ffi::IoClock>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::POSITION,
        size: mem::size_of::<ffi::IoPosition>(),
    })?)?;

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::PARAM_BUFFERS,
        id::Param::BUFFERS,
        |obj| {
            // **Three, because two is the number livemix's own pool deadlocks
            // at.** The default is what decides this, for the reason spelled
            // out under `SIZE` below: PipeWire fixates a range to its default
            // and then takes `SPA_MIN` of that (`pw_buffers_negotiate`), so a
            // default of one contributes the smallest number anybody could ask
            // for and leaves the count entirely to the peer.
            //
            // Two is not enough. An output port parks one buffer in each of the
            // two async slots, and the only unconditional release is the one
            // `have_data` performs on the buffer it *displaces* -- which
            // happens after the next cycle has already tried to acquire. So the
            // pool turns over only while the peer is also acking, and a peer
            // that stops acking wedges it: every later cycle finds both buffers
            // held and counts an `output_xruns`. PipeWire's control mixer stops
            // acking for exactly one input livemix used to send constantly, an
            // empty sequence (`spa/plugins/control/mixer.c` skips a sequence it
            // cannot read a control out of, *before* it writes `NEED_DATA`), so
            // a MIDI output patched to a device xran on every cycle forever.
            // The third buffer is the slack that makes the displaced-buffer
            // release enough on its own; `publish_events` no longer sends the
            // empty sequence either, and either fix alone would have done it.
            obj.property(id::ParamBuffers::BUFFERS).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| choice.write((3, 1, 32)),
            )?;

            obj.property(id::ParamBuffers::BLOCKS).write(1i32)?;

            // **A sequence is sized in bytes, and the quantum has nothing to
            // say about how many.** Everything below reasons from the largest
            // block livemix could be asked to run, because an audio buffer has
            // to hold one cycle of samples. A cycle of MIDI is however many
            // events happened to arrive in it, which is usually none and is
            // occasionally a patch dump — so the budget is a flat one, stated
            // here, and what happens when a cycle wants more than it is the
            // spill in `Processor`: the tail waits for the next cycle rather
            // than being dropped or the buffer being grown. See
            // `CONTROL_BUFFER_BYTES`.
            if signal.is_midi() {
                obj.property(id::ParamBuffers::SIZE).write_choice(
                    ChoiceType::RANGE,
                    Type::INT,
                    |choice| {
                        choice.write((
                            CONTROL_BUFFER_BYTES as i32,
                            CONTROL_BUFFER_BYTES as i32,
                            i32::MAX,
                        ))
                    },
                )?;

                // One byte, which is what a sequence's stride means: the buffer
                // is a run of bytes a `SPA_TYPE_Sequence` is written into, not
                // an array of fixed-width frames. A stride of four here would
                // have peers round every event payload up to a sample.
                obj.property(id::ParamBuffers::STRIDE).write(1)?;
                return Ok(());
            }

            // A SPA range choice is written (default, min, max) and the default
            // has to lie inside the range -- this previously advertised a
            // default of 512 against a minimum of 8192, which is not a range
            // any peer can intersect meaningfully.
            //
            // The default is the value that actually decides the outcome:
            // PipeWire parses this property as a plain Int (so it reads the
            // choice's default, not its bounds) and then takes the largest
            // default across both ends of the link, in `pw_buffers_negotiate`.
            // It therefore has to cover the largest quantum livemix could be
            // asked to run, exactly as PipeWire's own ports size theirs against
            // `clock.quantum-limit`. The minimum stays at the smallest block
            // livemix would accept.
            obj.property(id::ParamBuffers::SIZE).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| {
                    choice.write((
                        QUANTUM_LIMIT * mem::size_of::<f32>() as u32,
                        WANTED_BUFFER_SAMPLES * mem::size_of::<f32>() as u32,
                        i32::MAX,
                    ))
                },
            )?;

            obj.property(id::ParamBuffers::STRIDE)
                .write(mem::size_of::<f32>())?;
            Ok(())
        },
    )?)?;

    // Report the latency this port contributes so PipeWire can accumulate it
    // along the graph. Without this the node is a hole in that accumulation:
    // livemix is async, so it really does delay audio by a full cycle, and
    // every consumer downstream was being told nothing about it. The delay is
    // exactly one quantum whatever the rate or buffer size, so it is expressed
    // in quanta and the rate/nanosecond fields are left at zero.
    port.params.push(pod.clear_mut().embed(param::Latency {
        direction: Id(match port.direction {
            Direction::Input => 0,
            Direction::Output => 1,
        }),
        min_quantum: PROCESS_LATENCY_QUANTUM,
        max_quantum: PROCESS_LATENCY_QUANTUM,
        min_rate: 0,
        max_rate: 0,
        min_ns: 0,
        max_ns: 0,
    })?)?;

    port.params.set_writable(id::Param::FORMAT);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The pair a peer matches on, and the only thing a control format
    /// says.** A MIDI port that offered `application/midi`, or that carried an
    /// `audio.` property alongside these, is one PipeWire will not link to
    /// anything — and the failure is a port that simply never connects, with
    /// nothing logged anywhere to say why.
    #[test]
    fn a_midi_port_offers_application_control() {
        let mut pod = pod::array();

        // Read back as `Param::FORMAT` rather than the `ENUM_FORMAT` a port
        // advertises under, because `object::Format` is pinned to that id and
        // the id is not this function's to choose: it writes two properties into
        // whichever object its caller opened. Those two properties are the
        // whole of what is under test, and they are the same in both — which is
        // what makes "what livemix offers" and "what came back negotiated"
        // comparable at all.
        let object = pod
            .as_mut()
            .embed_object(id::ObjectType::FORMAT, id::Param::FORMAT, |obj| {
                write_control_format(obj)
            })
            .unwrap();

        let format = object.as_ref().read::<object::Format>().unwrap();

        assert_eq!(format.media_type, id::MediaType::APPLICATION);
        assert_eq!(format.media_sub_type, id::MediaSubType::CONTROL);
    }

    /// A MIDI port is one PipeWire port with no side, and publishes no
    /// `audio.channel` — the key names which speaker a signal is bound for, and
    /// a sequence is bound for none.
    #[test]
    fn a_midi_port_has_a_name_and_no_channel() {
        let midi = channel_props("keys", api::Channel::Mono, Kind::Mono, Signal::Midi, 0);
        assert_eq!(midi, ("keys".to_owned(), None));

        // Stereo asked for, and still one unsuffixed port: a sequence has no
        // sides to split into, whatever the layout says.
        let wide = channel_props("keys", api::Channel::Mono, Kind::Stereo, Signal::Midi, 0);
        assert_eq!(wide, ("keys".to_owned(), None));

        let (name, channel) =
            channel_props("mic", api::Channel::Mono, Kind::Stereo, Signal::Audio, 1);
        assert_eq!(name, "mic_FR");
        assert_eq!(channel.as_deref(), Some("FR"));
    }

    /// Both `format.dsp` strings are PipeWire's own vocabulary. A port that
    /// spelled its own is one no patchbay recognises as MIDI, which is a port
    /// that looks connectable and quietly is not.
    #[test]
    fn a_ports_dsp_format_is_pipewires_word_for_it() {
        assert_eq!(format_dsp(Signal::Audio), "32 bit float mono audio");
        assert_eq!(format_dsp(Signal::Midi), "8 bit raw midi");
    }
}
