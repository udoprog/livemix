//! What livemix wants of the PipeWire graph, and how it means to run in it.

use musli::{Decode, Encode};

use crate::{AudioBackendKind, ConfigField, ConfigKey, ConfigScope, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the defaults rather than to a half-read setting, which for this
/// setting means "no opinion about the quantum", not "force something we
/// guessed".
const VERSION: u32 = 1;

/// JSON envelope for [`GraphConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    quantum: Option<u32>,
    #[musli(default, skip_encoding_if = is_default)]
    rate: Option<u32>,
    #[musli(default, skip_encoding_if = is_default)]
    enforce: bool,
    #[musli(default, skip_encoding_if = is_default)]
    realtime: Option<bool>,
    #[musli(default, skip_encoding_if = is_default)]
    backend: Option<AudioBackendKind>,
    #[musli(default, skip_encoding_if = is_default)]
    latency_compensation: Option<bool>,
    #[musli(default, skip_encoding_if = is_default)]
    async_outputs: bool,
}

/// The quantum livemix wants the graph to run at, whether it insists, and
/// whether its own audio thread runs at realtime priority.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GraphConfig {
    pub quantum: Option<u32>,
    pub rate: Option<u32>,
    pub enforce: bool,
    pub realtime: Option<bool>,
    pub backend: Option<AudioBackendKind>,
    /// Whether outputs hand their devices' latency back to what plays into
    /// the desk. `None` is the default, which is on.
    pub latency_compensation: Option<bool>,
    /// Whether what leaves the desk is handed on a cycle late, so a mix that
    /// runs long cannot make the graph late. Off unless turned on, and an
    /// absent value is off.
    pub async_outputs: bool,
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
            latency_compensation: stored.latency_compensation,
            async_outputs: stored.async_outputs,
        })
    }

    /// Whether latency compensation is on, reading no opinion as on.
    #[inline]
    pub fn compensates_latency(&self) -> bool {
        self.latency_compensation.unwrap_or(true)
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            quantum: self.quantum.map(clamp),
            rate: self.rate.map(clamp_rate),
            enforce: self.enforce,
            realtime: self.realtime,
            backend: self.backend,
            latency_compensation: self.latency_compensation,
            async_outputs: self.async_outputs,
        })
    }
}

/// Hold a wanted quantum inside what livemix can actually process.
fn clamp(quantum: u32) -> u32 {
    quantum.clamp(GraphConfig::MIN_QUANTUM, GraphConfig::MAX_QUANTUM)
}

/// And a wanted rate inside what is worth asking any machine for.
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
            latency_compensation: Some(false),
            async_outputs: true,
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
                latency_compensation: None,
                async_outputs: false,
            })
        );
    }

    /// The same for the backend, and for the same reason: a row from before
    /// anybody could choose one must not read as a choice having been made.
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
                latency_compensation: None,
                async_outputs: false,
            })
        );
    }

    /// And the same again for the rate, which is the third field added without a
    /// version bump.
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
                latency_compensation: None,
                async_outputs: false,
            })
        );
    }

    /// Latency compensation is on unless somebody turned it off, so a row from
    /// before the switch existed has to read as on and not as off.
    #[test]
    fn a_row_written_before_latency_compensation_compensates() {
        let payload = format!(r#"{{"version":{VERSION},"quantum":256}}"#);
        let config = GraphConfig::decode(&stored(&payload)).expect("a readable row");

        assert_eq!(config.latency_compensation, None);
        assert!(config.compensates_latency());

        let off = GraphConfig {
            latency_compensation: Some(false),
            ..config
        };

        let payload = off.encode().expect("an encodable row");
        let read = GraphConfig::decode(&payload).expect("a readable row");
        assert!(!read.compensates_latency());
    }

    /// A rate is held inside what livemix can be asked for, exactly as a quantum
    /// is — and for the same reason, which is a field somebody can type into.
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
                latency_compensation: None,
                async_outputs: false,
            })
        );
    }

    #[test]
    fn an_unreadable_setting_becomes_no_opinion() {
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
                latency_compensation: None,
                async_outputs: false,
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
                latency_compensation: None,
                async_outputs: false,
            })
        );
    }

    /// Async outputs are off unless turned on, so a row from before the switch
    /// existed reads as off, and turning them on survives the round trip.
    #[test]
    fn async_outputs_are_off_unless_turned_on() {
        let payload = format!(r#"{{"version":{VERSION},"quantum":256}}"#);
        let config = GraphConfig::decode(&stored(&payload)).expect("a readable row");
        assert!(!config.async_outputs);

        let on = GraphConfig {
            async_outputs: true,
            ..config
        };

        let payload = on.encode().expect("an encodable row");
        assert_eq!(GraphConfig::decode(&payload), Some(on));

        let off = GraphConfig::default().encode().expect("an encodable row");
        let json = crate::ValueExt::to_json(&off).expect("JSON");
        assert!(!json.contains("async"), "an off switch is left out: {json}");
    }
}
