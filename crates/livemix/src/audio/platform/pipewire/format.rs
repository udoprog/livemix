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
pub(super) const CONTROL_BUFFER_BYTES: u32 = 20480;

const _: () = assert!(CONTROL_BUFFER_BYTES as usize >= crate::mixer::EVENT_BYTES + 1024);

/// The processing latency livemix adds, in quanta: none, since the output side
/// delivers the cycle's own mix. See `schedule`.
pub(super) const PROCESS_LATENCY_QUANTUM: f32 = 0.0;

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

/// What one of livemix's ports has negotiated, as the mixer counts it: `None`
/// before anything has, or for a format livemix would not have accepted.
pub(super) fn negotiated(port: &Port) -> Option<Format> {
    let [param] = port.params.get(id::Param::FORMAT) else {
        return None;
    };

    let format = param.value.as_ref().read::<object::Format>().ok()?;

    match format.media_type {
        id::MediaType::AUDIO => {
            let negotiated = param.value.as_ref().read::<object::AudioFormat>().ok()?;
            audio_format(&negotiated)
        }
        id::MediaType::APPLICATION => control_format(),
        _ => None,
    }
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

/// Which kind of livemix node a port is on, which is what PipeWire names a
/// port after: a stream's from its own side, a device's from what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PortRole {
    /// A capture stream's port: `input_<position>`.
    StreamInput,
    /// A playback stream's port: `output_<position>`.
    StreamOutput,
    /// A virtual sink's port: `playback_<position>`.
    Sink,
    /// A virtual source's port: `capture_<position>`.
    Source,
    /// A virtual sink's monitor port, carrying what plays into it:
    /// `monitor_<position>`.
    Monitor,
}

impl PortRole {
    fn prefix(self) -> &'static str {
        match self {
            Self::StreamInput => "input",
            Self::StreamOutput => "output",
            Self::Sink => "playback",
            Self::Source => "capture",
            Self::Monitor => "monitor",
        }
    }

    /// The `port.group` PipeWire's own nodes give the same kind of port.
    fn group(self) -> &'static str {
        match self {
            Self::StreamInput | Self::StreamOutput => "stream.0",
            Self::Sink => "playback",
            Self::Source => "capture",
            Self::Monitor => "monitor",
        }
    }
}

/// What one port of livemix's says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PortNames {
    /// `port.name`, as PipeWire would name it: `input_FL`, or for MIDI the
    /// side alone, as it names a control port.
    pub(super) name: String,
    /// `port.alias`: the strip and the channel, `bt FL`, and on a monitor
    /// `bt monitor FL`.
    pub(super) alias: String,
    /// `audio.channel`; none for MIDI.
    pub(super) channel: Option<Cow<'static, str>>,
    /// `port.group`.
    pub(super) group: &'static str,
}

/// The names of one channel of a strip, carried on a port in `role`.
pub(super) fn port_names(
    role: PortRole,
    strip: &str,
    channel: api::Channel,
    kind: Kind,
    signal: Signal,
    index: usize,
) -> PortNames {
    let position = if signal.is_midi() {
        None
    } else if !kind.is_stereo() {
        Some(channel.as_prop_value())
    } else if index == 0 {
        Some(Cow::Borrowed("FL"))
    } else {
        Some(Cow::Borrowed("FR"))
    };

    let prefix = role.prefix();

    let (name, label) = match &position {
        Some(position) => (format!("{prefix}_{position}"), position.as_ref()),
        None => (prefix.to_owned(), "MIDI"),
    };

    let alias = match role {
        PortRole::Monitor => format!("{strip} monitor {label}"),
        _ => format!("{strip} {label}"),
    };

    PortNames {
        name,
        alias: alias.trim().to_owned(),
        channel: position,
        group: role.group(),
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
                |choice| choice.write((3, 1, 32)),
            )?;

            obj.property(id::ParamBuffers::BLOCKS).write(1i32)?;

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

                obj.property(id::ParamBuffers::STRIDE).write(1)?;
                return Ok(());
            }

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
    // Writable is what asks PipeWire to say what a link carries back; see the
    // `latency` module.
    port.params.set_writable(id::Param::LATENCY);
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

    /// **A port is named as PipeWire names its own**: a stream's from its
    /// side, a device's from what it does, with the strip's name kept in the
    /// alias. A MIDI port is named by its side alone, as PipeWire names a
    /// control port, and publishes no `audio.channel`: a sequence is bound for
    /// no speaker.
    #[test]
    fn a_port_is_named_as_pipewire_names_its_own() {
        let names = |role, kind, signal, index| {
            let names = port_names(role, "bt", api::Channel::Mono, kind, signal, index);
            (names.name, names.alias, names.channel, names.group)
        };

        assert_eq!(
            names(PortRole::StreamInput, Kind::Stereo, Signal::Audio, 0),
            (
                "input_FL".to_owned(),
                "bt FL".to_owned(),
                Some(Cow::Borrowed("FL")),
                "stream.0"
            )
        );
        assert_eq!(
            names(PortRole::StreamOutput, Kind::Stereo, Signal::Audio, 1).0,
            "output_FR"
        );
        assert_eq!(
            names(PortRole::StreamInput, Kind::Mono, Signal::Audio, 0).0,
            "input_MONO"
        );
        assert_eq!(
            names(PortRole::Sink, Kind::Stereo, Signal::Audio, 0),
            (
                "playback_FL".to_owned(),
                "bt FL".to_owned(),
                Some(Cow::Borrowed("FL")),
                "playback"
            )
        );
        assert_eq!(
            names(PortRole::Source, Kind::Mono, Signal::Audio, 0),
            (
                "capture_MONO".to_owned(),
                "bt MONO".to_owned(),
                Some(Cow::Borrowed("MONO")),
                "capture"
            )
        );
        assert_eq!(
            names(PortRole::Monitor, Kind::Stereo, Signal::Audio, 1),
            (
                "monitor_FR".to_owned(),
                "bt monitor FR".to_owned(),
                Some(Cow::Borrowed("FR")),
                "monitor"
            )
        );
        assert_eq!(
            names(PortRole::StreamInput, Kind::Stereo, Signal::Midi, 2),
            ("input".to_owned(), "bt MIDI".to_owned(), None, "stream.0")
        );
        assert_eq!(
            names(PortRole::StreamOutput, Kind::Mono, Signal::Midi, 1).0,
            "output"
        );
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
