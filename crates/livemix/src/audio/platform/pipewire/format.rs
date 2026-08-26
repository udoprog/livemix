//! What livemix tells the graph it carries, and what it accepts back.
//!
//! One subject, said to several audiences: a node's `EnumFormat`, the format
//! inside a `PortConfig`, the buffer sizes a port advertises, and the clock the
//! whole graph is asked to run at. They are gathered here because they have to
//! agree — a rate advertised in one and negotiated in another is a device that
//! describes itself two ways, and a buffer sized against a quantum the graph is
//! not running is one that cannot hold a cycle.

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
/// **A flat number, because the quantum is not a bound on it.** An audio buffer
/// holds one cycle of samples and is sized from the largest cycle livemix will
/// run; a cycle of MIDI holds whatever arrived, which is nearly always nothing
/// and is occasionally a system-exclusive dump of several kilobytes. There is no
/// arithmetic that turns one into the other.
///
/// Four kilobytes is chosen against what actually passes: a controller moving
/// every one of its faders at once is a few hundred bytes, and a patch dump is
/// a few kilobytes.
///
/// **What overruns it is carried, one whole message at a time.** A cycle
/// holding more than fits publishes as many messages as it can and the rest
/// lead the next cycle; see [`crate::mixer::Events`]. What is *not* possible is
/// splitting one — a sequence item is a whole message, and half of a sysex is a
/// receiver waiting for a terminator that never comes — so a single message
/// larger than a whole buffer is dropped and counted instead. That is the one
/// bound this number really sets, which is why it is comfortably above the
/// dumps anybody sends rather than merely above the average cycle.
pub(super) const CONTROL_BUFFER_BYTES: u32 = 4096;

/// The processing latency livemix adds, in quanta.
///
/// The node is async, so a block read in one cycle is handed to consumers in
/// the next: exactly one quantum, independent of rate or buffer size.
pub(super) const PROCESS_LATENCY_QUANTUM: f32 = 1.0;

/// The property that says a node in the graph is one of livemix's, and which
/// port it stands for.
///
/// Not a `prop::` constant, because it is livemix's own name rather than one
/// PipeWire defines: everything in `protocol::prop` is a key somebody else also
/// writes.
pub(super) const LIVEMIX_PORT: &str = "livemix.port";

/// One layout of audio, written into whichever object asked for it.
///
/// Shared by the node's `EnumFormat` and the format inside its `PortConfig`,
/// which differ only in the one thing a caller passes: what the samples are laid
/// out as. Written once because everything else about them — the rate, the
/// width, and where each channel sits — is the same fact said to two readers,
/// and two copies of it is how a device comes to describe itself as mono in one
/// breath and stereo in the next.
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
///
/// Named rather than formatted so the value can be published without
/// allocating. Only the two the mixer accepts are spelled out; see
/// [`audio_format`].
pub(super) fn format_name(format: id::AudioFormat) -> Option<&'static str> {
    match format {
        id::AudioFormat::F32P => Some("F32P"),
        id::AudioFormat::F32 => Some("F32"),
        _ => None,
    }
}

/// Publish what the daemon says about the graph clock, and whether it can be
/// told otherwise.
///
/// Logged as well as published: what the graph is running is the first thing
/// wanted when latency is in question, and it should not take a browser to see
/// it. Only called when something actually changed, so this stays a handful of
/// lines per session.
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
///
/// Wanting no particular quantum is an opinion too: what it asks for is a graph
/// that is not forced at all, so enforcing it releases a force somebody else
/// has put on rather than leaving it standing. The same for the rate.
///
/// The comparison is against what the daemon holds rather than against what was
/// written last, because the case worth handling is precisely the one where
/// something else has changed it since.
///
/// **One switch covers both**, since `enforce` is a question about the graph
/// drifting off what livemix asked for and a rate drifts the same way a quantum
/// does. Each is compared and written on its own, so a graph already at the
/// wanted rate is not re-driven for the sake of a quantum that moved.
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
///
/// The mixer only ever sees formats that got past here, which is what lets its
/// per-cycle check be a single rate comparison.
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
///
/// The counterpart of [`write_audio_format`], and shorter for the reason the
/// signal itself is: everything that makes an audio format an argument — the
/// sample layout, the rate, how many channels there are and where each one sits
/// — is a question about samples. A sequence has none of them. What is left is
/// the pair that says which kind of thing this is at all.
///
/// `application/control` rather than `application/midi`: the control subtype is
/// the one carried as a `SPA_TYPE_Sequence` of timestamped items, which is what
/// a DSP-side MIDI port in PipeWire actually hands over. The `midi` subtype
/// names a raw byte stream at the graph's edge, and nothing inside the graph
/// speaks it.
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
///
/// The counterpart of [`audio_format`], and it has nothing to check. That
/// function exists because a negotiated audio format can still be something the
/// mixer cannot process — the wrong sample layout, more than one channel, no
/// rate at all — and a channel is better left silent than played back wrongly.
/// A control format is the media type and the subtype and nothing else, and
/// both were matched to get here.
///
/// Written as a function all the same, so the two paths through
/// [`super::AudioBackend`] read alike and the day this grows a condition there
/// is somewhere for it to go.
pub(super) fn control_format() -> Option<Format> {
    Some(Format::Midi)
}

/// The PipeWire `port.name` and `audio.channel` for one channel of a livemix
/// port.
///
/// A mono port keeps its own name and channel mapping. A stereo port is two
/// PipeWire ports, so each side is suffixed and pinned to front left/right,
/// the convention peers use to recognize a stereo pair, regardless of the
/// channel configured on the port itself.
///
/// A MIDI port is always one PipeWire port and carries no `audio.channel` at
/// all, which is why that half of the answer is optional: the key names which
/// speaker a signal is destined for, and a sequence is not destined for one.
/// Writing `MONO` there instead would put a MIDI port in front of every tool
/// that lists channels by looking for it.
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
///
/// Both strings are PipeWire's own vocabulary rather than livemix's — they are
/// what `pipewire-jack` and the session managers match on, so a port that spelled
/// its own would be one nothing recognises as MIDI at all.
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
            // Advertise a *single* rate, the graph clock rate, not a range.
            // livemix has no inline resampler and always processes at the
            // driver clock, so it must only accept that one rate. Advertising a
            // range that includes a source's native rate (e.g. 44100) lets
            // PipeWire link the source without a resampler; livemix then
            // consumes that slower-rate stream at the graph clock and starves
            // by exactly the rate ratio (44100/48000, about 8%). Pinning the rate
            // forces PipeWire to insert the resampler on the source side
            // instead.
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
            obj.property(id::ParamBuffers::BUFFERS).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| choice.write((1, 1, 32)),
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
    ///
    /// Asserted beside the stereo answer, because what makes this right is that
    /// it is *different*: the same call on an audio strip is what splits a pair
    /// into front left and front right.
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
