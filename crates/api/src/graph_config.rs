//! What livemix wants of the PipeWire graph, and how it means to run in it.
//!
//! Unlike the other application-level settings, this one is not a preference
//! about how something is drawn: the server acts on it, so it is defined here
//! rather than in the web crate. Both ends read the same envelope out of the
//! `graph` config row, and the server is the one that turns it into a write on
//! the daemon's `settings` metadata.
//!
//! The audio thread's priority sits here beside the quantum because it is the
//! same trade said the other way round (how little latency to ask the machine
//! for, and how much of the machine to take in order to hold it), and because
//! both are acted on by the server rather than drawn by a client.

use musli::{Decode, Encode};

use crate::{AudioBackendKind, ConfigField, ConfigKey, ConfigScope, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the defaults rather than to a half-read setting, which for this
/// setting means "no opinion about the quantum", not "force something we
/// guessed".
const VERSION: u32 = 1;

/// JSON envelope for [`GraphConfig`].
///
/// Kebab-case like every other key livemix stores. Nothing here is spelled with
/// two words, and saying it on the type is what keeps the first one that is from
/// being a decision.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    /// Absent is livemix having no opinion about the quantum, which is what a
    /// payload written before anybody picked one says by saying nothing. A
    /// field at its default is left out for that reason wherever livemix stores
    /// one: what is in the row is then what somebody actually set.
    #[musli(default, skip_encoding_if = is_default)]
    quantum: Option<u32>,
    /// Absent is livemix having no opinion about the rate, which is what every
    /// payload written before it could be asked for says by saying nothing.
    ///
    /// **Adding it is deliberately not a version bump**, for the reason `backend`
    /// was not: an older row gives this field up and keeps the rest, exactly as a
    /// row from before it existed does. `a_row_written_before_the_rate_could_be_set`
    /// is what says so.
    #[musli(default, skip_encoding_if = is_default)]
    rate: Option<u32>,
    #[musli(default, skip_encoding_if = is_default)]
    enforce: bool,
    /// Absent is livemix having no opinion, which for this field means deferring
    /// to how the process was launched. That is what a payload written before
    /// anybody touched the switch says by saying nothing, which is why adding it
    /// is not a version bump: an older row gives this field up and keeps the
    /// rest, exactly as a row from before it existed does.
    #[musli(default, skip_encoding_if = is_default)]
    realtime: Option<bool>,
    /// Absent is livemix having no opinion, deferring to `--audio-backend` and
    /// through that to the best one this build can run. Present is somebody
    /// having named one since — and it is kept even when that one will not
    /// start, because a daemon that is down is not an answer being wrong. See
    /// [`AudioBackendKind`].
    #[musli(default, skip_encoding_if = is_default)]
    backend: Option<AudioBackendKind>,
}

/// The quantum livemix wants the graph to run at, whether it insists, and
/// whether its own audio thread runs at realtime priority.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GraphConfig {
    /// The wanted quantum in frames, or `None` for no opinion, which leaves the
    /// graph to negotiate its own, as it does with livemix absent.
    pub quantum: Option<u32>,
    /// The rate livemix wants the graph to run at in Hz, or `None` for no
    /// opinion, which leaves it to whatever the graph or the device settled on.
    ///
    /// **Not the same kind of ask as the quantum, on either backend.** A graph
    /// takes it or does not, exactly as with the quantum; a device is asked
    /// through `MATCH_FORMAT`, which runs the *engine* at this rate rather than
    /// resampling into it, and is refused outright while another application has
    /// the engine at something else. So a wanted rate that is not in force is the
    /// ordinary case rather than a fault, and is reported rather than corrected —
    /// the same treatment a backend that will not start gets.
    pub rate: Option<u32>,
    /// Whether the wanted quantum is held for as long as livemix runs: applied
    /// on startup, and re-applied whenever anything else moves the graph off it.
    ///
    /// With this off, the quantum is only written when explicitly applied, and
    /// whatever changes it afterwards is left alone.
    pub enforce: bool,
    /// Whether livemix's audio thread asks to preempt the rest of the machine.
    ///
    /// `None` is no opinion, and defers to whatever the server was launched as,
    /// which is realtime unless it was told otherwise. That is deliberately not
    /// the same as `Some(true)`: whether realtime is available at all is a fact
    /// about the machine and its limits, so how livemix was *started* is the
    /// better default than anything a browser could have stored, and a stored
    /// value is only ever somebody having overruled it since.
    ///
    /// Read back through `GraphClockEvent::realtime_wanted` rather than drawn
    /// from directly, so that no client has to know the launch default in order
    /// to show the switch.
    pub realtime: Option<bool>,
    /// Which audio stack livemix runs on, or `None` for no opinion, which
    /// defers to how the process was launched and through that to the best one
    /// this build can run.
    ///
    /// **A value here is kept even when it names something that will not
    /// start.** Whether a backend is available is a fact about the machine this
    /// minute — a daemon that is down comes back — and replacing the answer with
    /// one that happens to work would throw away what was actually asked for.
    /// What livemix does instead is report it; see `AudioBackendStatus`.
    pub backend: Option<AudioBackendKind>,
}

impl GraphConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Graph.key();

    /// The graph is the machine's, not one viewer's: a client that moves the
    /// quantum moves it for everyone, whichever session it is in.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The smallest quantum worth asking for. Below this the cycle is shorter
    /// than the wakeup jitter of a general-purpose kernel, so the only thing that
    /// grows is the xrun count.
    pub const MIN_QUANTUM: u32 = 16;

    /// The largest quantum livemix can mix in one cycle.
    ///
    /// Its realtime buffers are provisioned to exactly this on the control plane
    /// (see `livemix::MAX_BLOCK_FRAMES`, which is checked against it), and it is
    /// also PipeWire's own default `clock.quantum-limit`. A graph forced past it
    /// is one livemix would have to drop cycles from, so the value is clamped
    /// here rather than refused there.
    pub const MAX_QUANTUM: u32 = 8192;

    /// The sizes offered as ready-made choices. Powers of two, because every
    /// device and every other client is thinking in them.
    pub const CHOICES: [u32; 9] = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096];

    /// The lowest rate worth asking for, which is the telephone band and below
    /// anything a desk is used at. A floor rather than a recommendation: what
    /// this is guarding against is a field that can be given a rate of three.
    pub const MIN_RATE: u32 = 8_000;

    /// The highest. Past this the cycle is shorter than the wakeup jitter of a
    /// general-purpose kernel at any usable block size, and nothing livemix does
    /// benefits.
    pub const MAX_RATE: u32 = 768_000;

    /// The rates offered as ready-made choices.
    ///
    /// **Both families, because they are not interchangeable.** 44.1k and its
    /// multiples are what a CD and most music is; 48k and its multiples are what
    /// video, and every desktop audio stack, defaults to. A machine asked for one
    /// while its content is the other resamples everything, which is the thing
    /// choosing a rate deliberately is for.
    pub const RATES: [u32; 8] = [
        44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000,
    ];

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            quantum: stored.quantum.map(clamp),
            rate: stored.rate.map(clamp_rate),
            enforce: stored.enforce,
            realtime: stored.realtime,
            backend: stored.backend,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            quantum: self.quantum.map(clamp),
            rate: self.rate.map(clamp_rate),
            enforce: self.enforce,
            realtime: self.realtime,
            backend: self.backend,
        })
    }
}

/// Hold a wanted quantum inside what livemix can actually process.
fn clamp(quantum: u32) -> u32 {
    quantum.clamp(GraphConfig::MIN_QUANTUM, GraphConfig::MAX_QUANTUM)
}

/// And a wanted rate inside what is worth asking any machine for.
///
/// **Clamped where the quantum is clamped and for the same reason**: these are
/// bounds on what livemix can be asked, not on what a particular machine will
/// take. What *that* machine reports is warned about and never corrected, so a
/// setting made on one desk still says what it meant on another.
fn clamp_rate(rate: u32) -> u32 {
    rate.clamp(GraphConfig::MIN_RATE, GraphConfig::MAX_RATE)
}

#[cfg(test)]
mod tests {
    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what an older livemix left behind and what this has
    /// to go on reading — a `Stored` built in Rust would only ever test this
    /// build against itself.
    fn stored(json: &str) -> crate::Value {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    use super::{GraphConfig, VERSION};

    #[test]
    fn a_wanted_quantum_survives_the_round_trip() {
        let config = GraphConfig {
            quantum: Some(256),
            rate: None,
            enforce: true,
            realtime: Some(false),
            backend: Some(crate::AudioBackendKind::Wasapi),
        };

        let payload = config.encode().unwrap();
        assert_eq!(GraphConfig::decode(&payload), Some(config));
    }

    /// The switch is the one field whose absence is not the same as `false`: it
    /// means the launch default stands, so a row written before it existed has to
    /// read back as no opinion rather than as realtime having been turned off.
    #[test]
    fn a_row_written_before_the_switch_existed_has_no_opinion() {
        let payload = format!(r#"{{"version":{VERSION},"quantum":128,"enforce":true}}"#);

        assert_eq!(
            GraphConfig::decode(&stored(&payload)),
            Some(GraphConfig {
                quantum: Some(128),
                rate: None,
                enforce: true,
                realtime: None,
                backend: None,
            })
        );
    }

    /// The same for the backend, and for the same reason: a row from before
    /// anybody could choose one must not read as a choice having been made.
    ///
    /// **Adding the field was deliberately not a version bump**, so this is the
    /// test that says an older row still reads at all rather than falling back to
    /// the defaults wholesale and losing the quantum with it.
    #[test]
    fn a_row_written_before_the_backend_could_be_chosen_has_no_opinion() {
        let payload = format!(r#"{{"version":{VERSION},"quantum":64,"realtime":true}}"#);

        assert_eq!(
            GraphConfig::decode(&stored(&payload)),
            Some(GraphConfig {
                quantum: Some(64),
                rate: None,
                enforce: false,
                realtime: Some(true),
                backend: None,
            })
        );
    }

    /// And the same again for the rate, which is the third field added without a
    /// version bump.
    ///
    /// **Every one of these tests is the same assertion about a different
    /// field**, and that is the point: the envelope grows by fields whose absence
    /// means "nobody said", so the thing that has to keep being true is that an
    /// older row reads *at all* rather than falling back to the defaults
    /// wholesale and losing the quantum somebody did set.
    #[test]
    fn a_row_written_before_the_rate_could_be_set() {
        let payload = format!(r#"{{"version":{VERSION},"quantum":256,"enforce":true}}"#);

        assert_eq!(
            GraphConfig::decode(&stored(&payload)),
            Some(GraphConfig {
                quantum: Some(256),
                rate: None,
                enforce: true,
                realtime: None,
                backend: None,
            })
        );
    }

    /// A rate is held inside what livemix can be asked for, exactly as a quantum
    /// is — and for the same reason, which is a field somebody can type into.
    ///
    /// What a *machine* will take is deliberately not checked here: that is a
    /// fact about this minute, and a setting made on one desk has to survive
    /// being read on another. The page warns and does not correct.
    #[test]
    fn a_rate_nothing_could_run_is_brought_back_in_range() {
        let payload = format!(r#"{{"version":{VERSION},"rate":3}}"#);

        assert_eq!(
            GraphConfig::decode(&stored(&payload)).and_then(|c| c.rate),
            Some(GraphConfig::MIN_RATE)
        );

        let payload = format!(r#"{{"version":{VERSION},"rate":99999999}}"#);

        assert_eq!(
            GraphConfig::decode(&stored(&payload)).and_then(|c| c.rate),
            Some(GraphConfig::MAX_RATE)
        );

        // And every offered rate passes through untouched, which is what says the
        // bounds are wide enough to hold the list they are guarding.
        for rate in GraphConfig::RATES {
            let payload = format!(r#"{{"version":{VERSION},"rate":{rate}}}"#);

            assert_eq!(
                GraphConfig::decode(&stored(&payload)).and_then(|c| c.rate),
                Some(rate),
                "{rate} is offered and does not survive being stored"
            );
        }
    }

    /// A backend that this build cannot run is still read back as what it says.
    ///
    /// **This is the whole of the stored-setting decision in one assertion.**
    /// Whether a backend is available is a fact about the machine this minute;
    /// decoding is not the place that gets to have an opinion about it, and a row
    /// naming PipeWire has to survive being read on Windows so that it is still
    /// there when it is read on Linux.
    #[test]
    fn a_backend_this_build_cannot_run_still_reads_back() {
        let payload = format!(r#"{{"version":{VERSION},"backend":"pipewire"}}"#);

        assert_eq!(
            GraphConfig::decode(&stored(&payload)),
            Some(GraphConfig {
                quantum: None,
                rate: None,
                enforce: false,
                realtime: None,
                backend: Some(crate::AudioBackendKind::PipeWire),
            })
        );
    }

    #[test]
    fn an_unreadable_setting_becomes_no_opinion() {
        // A future version, and a payload that is not this setting at all. Both
        // have to read as "no quantum wanted" rather than as a quantum of zero.
        let ahead = format!(r#"{{"version":{},"quantum":256}}"#, VERSION + 1);
        assert_eq!(GraphConfig::decode(&stored(&ahead)), None);
        assert_eq!(GraphConfig::decode(&stored("{}")), None);
        assert_eq!(GraphConfig::decode(&stored("null")), None);
        assert_eq!(GraphConfig::default().quantum, None);
    }

    #[test]
    fn a_quantum_livemix_could_not_mix_is_brought_back_in_range() {
        let payload = r#"{"version":1,"quantum":65536,"enforce":true}"#;

        assert_eq!(
            GraphConfig::decode(&stored(payload)),
            Some(GraphConfig {
                quantum: Some(GraphConfig::MAX_QUANTUM),
                rate: None,
                enforce: true,
                realtime: None,
                backend: None,
            })
        );

        let payload = r#"{"version":1,"quantum":1}"#;

        assert_eq!(
            GraphConfig::decode(&stored(payload)),
            Some(GraphConfig {
                quantum: Some(GraphConfig::MIN_QUANTUM),
                rate: None,
                enforce: false,
                realtime: None,
                backend: None,
            })
        );
    }
}
