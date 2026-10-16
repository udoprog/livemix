//! MIDI probes through the **real** daemon and transport.
//!
//! # Why this exists at all
//!
//! MIDI input was broken from the moment the feature landed, and twelve
//! `midi::` e2e tests ran green across every sweep of that period. They were
//! diffed either side of the delivery fix and came out *identical* — same
//! tests, same outcomes — because they seed traffic by calling
//! `Shared::on_midi_message` directly, which enters after the transport, the
//! cycle, the ear and `deliver_controllers`. They assert what happens once livemix
//! *has* a message. They cannot fail when livemix never gets one.
//!
//! `mixer::testing`'s rig was taught to hold events back unless
//! `Deliveries::carries_events(true)` was called for the port, which catches the
//! whole class from below. **It still cannot reach this**, and that is the
//! point: the bug lived in `PipeWireDeliveries` — the one `Deliveries`
//! implementation the rig does not model — so a rig that now does exactly as it
//! is told says nothing whatever about the real transport.
//!
//! So this stands a real backend up against a real sequencer and asserts a byte
//! got through.
//!
//! # Running it
//!
//! Ignored by default, because it needs PipeWire, an ALSA sequencer and the
//! kernel's Midi Through — it runs on a developer's machine and in nobody's CI.
//!
//! ```text
//! cargo test -p livemix -- --ignored a_message_sent_to_midi_through_reaches_the_ear
//! ```
//!
//! The virtual-instrument probe only needs PipeWire, with no ALSA sequencer or
//! native links: `--ignored a_virtual_instrument_moves_the_input_meter_without_native_links`.
//!
//! When it fails, the question is always *which half*, and the two are told
//! apart from outside this file:
//!
//! ```text
//! aseqdump -p 14:0                  # in one terminal
//! aseqsend -p 14:0 "90 3C 64"       # in another
//! ```
//!
//! A `Note on` in `aseqdump` means the message left the sequencer and livemix
//! did not hear it, which is this crate's fault. Nothing there means the
//! sequencer never carried it, which is not.
//!
//! **`aseqsend` exits `0` even when it did nothing at all** — a bad `-p`, or
//! hex it read as a filename — so its status is never evidence that a message
//! was sent. `aseqdump` is the independent witness, and it is the check that is
//! missing whenever the answer is "nothing arrived".

use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::Wake;
use crate::audio::AudioBackend;

/// The kernel's Midi Through, which every ALSA install has at the same address.
const MIDI_THROUGH: &str = "14:0";

/// The connection a strike on the virtual instrument comes from, where a
/// test is not about whose strike it is. A key held down belongs to the
/// browser that struck it, and every test here has one browser in it.
const HAND: usize = 0;

/// A note-on: channel 1, middle C, velocity 100.
const NOTE_ON: &str = "90 3C 64";
const NOTE_ON_BYTES: [u8; 3] = [0x90, 0x3C, 0x64];

/// How long to keep trying before calling it silence.
const PATIENCE: Duration = Duration::from_secs(20);

/// How often to re-send while waiting.
const RESEND: Duration = Duration::from_millis(250);

#[test]
fn the_mixer_requests_a_driver_even_without_native_links() {
    for icon in [None, Some("livemix")] {
        let properties = super::mixer_properties(icon);
        assert_eq!(properties.get("media.class"), None);
        assert_eq!(properties.get("node.always-process"), Some("true"));
        assert_eq!(properties.get("node.driver"), None);
        assert_eq!(properties.get("device.icon-name"), icon);
        assert_eq!(properties.get("application.name"), Some("livemix"));
        assert_eq!(properties.get("application.id"), Some("livemix"));
        assert_eq!(properties.get("application.icon-name"), icon);
    }
}

/// libpipewire fills these in for a client linked against it; livemix speaks
/// the protocol itself, so `wpctl status` showed `(null)` until it sent them.
#[test]
fn the_client_names_its_process_user_and_host() {
    let identity = crate::audio::Identity {
        icon: Some("livemix".to_owned()),
        binary: Some("livemix".to_owned()),
        user: Some("mixer".to_owned()),
        host: Some("desk".to_owned()),
    };

    let properties = super::client_properties(&identity);
    let pid = std::process::id().to_string();

    assert_eq!(properties.get("application.name"), Some("livemix"));
    assert_eq!(properties.get("application.id"), Some("livemix"));
    assert_eq!(properties.get("application.icon-name"), Some("livemix"));
    assert_eq!(properties.get("application.process.id"), Some(pid.as_str()));
    assert_eq!(
        properties.get("application.process.binary"),
        Some("livemix")
    );
    assert_eq!(properties.get("application.process.user"), Some("mixer"));
    assert_eq!(properties.get("application.process.host"), Some("desk"));

    let unknown = super::client_properties(&crate::audio::Identity::default());
    assert_eq!(unknown.get("application.process.id"), Some(pid.as_str()));
    assert_eq!(unknown.get("application.process.user"), None);
    assert_eq!(unknown.get("application.icon-name"), None);
}

/// No native link, audio endpoint or sequencer supplies a clock here. This
/// probes daemon scheduling as well as the actual injection and meter path.
#[test]
#[ignore = "needs a running PipeWire daemon; no audio hardware or ALSA sequencer required"]
fn a_virtual_instrument_moves_the_input_meter_without_native_links() -> Result<()> {
    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();
    let port = state.add_port(api::Direction::Input, api::Kind::None, true);
    let meter = state.ports().lock()[&port].meter.clone();
    state.set_virtual_instrument(true);
    state.add_graph_link(port, 0, crate::shared::virtual_instrument::rule());

    let notify = Arc::new(Wake::new()?);
    let shutdown = Arc::new(Wake::new()?);
    let client = shared.wake_client(notify.clone());
    let audio = thread::Builder::new()
        .name("livemix-internal-midi-probe".to_owned())
        .spawn({
            let shutdown = shutdown.clone();
            move || -> Result<()> {
                let mut backend = super::AudioBackend::new(
                    &shutdown,
                    &notify,
                    &client,
                    Arc::new(crate::network::Engine::default()),
                    crate::audio::Identity::default(),
                    false,
                )?;
                backend.run()
            }
        })?;

    // One strike, not a resend loop: queue creation must wake reconciliation,
    // and the daemon must supply cycles without a physical connection.
    state.virtual_note(HAND, 0, 60, 96);
    let heard = wait_until(|| meter.load().midi > 0.0);
    let played = meter.load().message.read();
    state.virtual_note(HAND, 0, 60, 0);
    let released = wait_until(|| {
        matches!(
            meter.load().message.read(),
            api::MidiMessage::Voice { held: false, .. }
        )
    });
    state.set_virtual_instrument(false);
    let decayed = wait_until(|| meter.load().midi < 0.001);

    shutdown.signal()?;
    audio.join().expect("audio thread panicked")?;

    assert!(
        heard,
        "the internal strike never reached the production input meter"
    );
    assert!(matches!(
        played,
        api::MidiMessage::Voice {
            value: 96,
            held: true,
            ..
        }
    ));
    assert!(released, "the same unlinked path must deliver the note-off");
    assert!(
        decayed,
        "disabling the source must not suspend its meter's clock"
    );
    Ok(())
}

fn wait_until(mut ready: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if ready() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

/// **A MIDI message sent into the sequencer reaches the desk's ear.**
#[test]
#[ignore = "needs PipeWire, an ALSA sequencer and Midi Through; see this module's docs"]
fn a_message_sent_to_midi_through_reaches_the_ear() -> Result<()> {
    let config = crate::config::Config::new();
    let shared = crate::shared::Shared::from_config(
        &config,
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();

    let device = state.add_port(api::Direction::Input, api::Kind::None, true);

    crate::shared::midi_testing::own(&state, api::MidiProtocol::Raw, Some(device), None);

    state.graph_links().lock().insert(
        api::GraphLinkId::random(),
        crate::shared::GraphLink {
            port: device,
            target: api::LinkTarget::Port { channel: 0 },
            direction: api::Direction::Input,
            rule: api::Rule::parse(
                "node.name = \"Midi-Bridge\" and port.alias = \"Midi Through:Midi Through Port-0\"",
            )?,
            enabled: true,
            failed: false,
        },
    );

    let notify = Arc::new(Wake::new()?);
    let shutdown = Arc::new(Wake::new()?);
    let client = shared.wake_client(notify.clone());
    let engine = Arc::new(crate::network::Engine::default());

    let audio = thread::Builder::new()
        .name("livemix-probe-audio".to_owned())
        .spawn({
            let shutdown = shutdown.clone();
            let notify = notify.clone();

            move || -> Result<()> {
                let mut backend = AudioBackend::new(
                    Some(api::AudioBackendKind::PipeWire),
                    &shutdown,
                    &notify,
                    &client,
                    engine,
                    crate::audio::Identity::default(),
                    false,
                )?;

                backend.run()
            }
        })?;

    let heard = wait_for_the_note(&shared);

    shutdown.signal()?;

    let ran = audio.join().expect("the audio thread panicked");

    ran?;

    assert!(
        heard,
        "no {NOTE_ON} reached the ear in {PATIENCE:?}.\n\
         Confirm the sequencer independently before suspecting this crate:\n  \
         aseqdump -p {MIDI_THROUGH}\n  \
         aseqsend -p {MIDI_THROUGH} \"{NOTE_ON}\"\n\
         A `Note on` there means it left the sequencer and livemix did not hear \
         it. Nothing there means it never left, and this test is not the thing \
         that is broken."
    );

    Ok(())
}

/// Send until the ring holds the note, or until [`PATIENCE`] runs out.
fn wait_for_the_note(shared: &crate::shared::Shared) -> bool {
    let deadline = Instant::now() + PATIENCE;

    while Instant::now() < deadline {
        send_note();
        thread::sleep(RESEND);

        let monitor = shared.shared().midi_monitor(0);

        if monitor
            .events
            .iter()
            .any(|event| event.data.starts_with(&NOTE_ON_BYTES))
        {
            return true;
        }
    }

    false
}

/// Put one note into Midi Through.
fn send_note() {
    let _ = Command::new("aseqsend")
        .args(["-p", MIDI_THROUGH, NOTE_ON])
        .output();
}

/// The fake Bluetooth sink the latency probe plays into.
const PROBE_SINK: &str = "livemix-latency-probe-sink";

/// What the fake sink reports, which is about what a Bluetooth speaker does.
const PROBE_SINK_NS: i64 = 200_000_000;
const PROBE_FAST_SINK: &str = "livemix-latency-probe-fast";

/// **A sink's latency reaches whatever plays into the desk**, and switching
/// compensation off puts the desk back to stating only its own.
///
/// A `pw-loopback` stands in for a Bluetooth speaker: its sink side is given a
/// latency offset, which PipeWire reports on its input ports the way a
/// Bluetooth sink reports its codec and transport delay. The desk routes an
/// input that stands as a device of its own to an output linked to that sink.
/// Set `LIVEMIX_PROBE_HOLD` to a number of seconds to keep the graph up for
/// `pw-dump` before compensation is switched off and it is torn down.
///
/// A silent `pw-cat` stays connected while the desk is toggled in both
/// directions, overrides and delays change, and routing changes. Its latency
/// is read back from the daemon, not from livemix's internal report. A routed
/// but unplugged output must never reduce the player's compensation.
#[test]
#[ignore = "needs PipeWire and a session manager, pw-loopback, pw-cli, pw-cat and pw-dump"]
fn a_sinks_latency_reaches_what_plays_into_the_desk() -> Result<()> {
    let _sink = latency_sink(PROBE_SINK)?;
    let _fast = latency_sink(PROBE_FAST_SINK)?;
    latency_probe()
}

fn latency_sink(name: &str) -> Result<ProbeChild> {
    Ok(ProbeChild(Command::new("pw-loopback")
        .args([
            "-n", name, "--capture-props",
            &format!("media.class=Audio/Sink node.name={name} priority.session=1 priority.driver=1 node.virtual=true"),
            "--playback-props", &format!("node.name={name}-out node.autoconnect=false"),
        ]).spawn()?))
}

fn latency_probe() -> Result<()> {
    anyhow::ensure!(
        wait_until_long(|| probe_node_id(PROBE_SINK).is_some()),
        "the fake sink never came up"
    );

    let id = probe_node_id(PROBE_SINK).unwrap_or_default();
    let offset = Command::new("pw-cli")
        .args([
            "set-param",
            &id,
            "Props",
            &format!("{{ latencyOffsetNsec: {PROBE_SINK_NS} }}"),
        ])
        .output()?;

    anyhow::ensure!(
        offset.status.success(),
        "the fake sink would not take its latency"
    );

    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();

    let output = state.add_port(api::Direction::Output, api::Kind::Stereo, false);
    let input = state.add_port(api::Direction::Input, api::Kind::Stereo, false);

    state.set_port_config(
        input,
        api::ConfigField::Name.key(),
        api::Value::from(String::from("latency probe")),
    );
    state.set_port_config(
        input,
        api::ConfigField::Device.key(),
        api::Value::from(true),
    );
    state.set_port_output_channels(input, output, api::ChannelMap::AUTO);
    // A routed but unplugged output must not turn a 200 ms device into a
    // 0–200 ms range, which pw_stream_get_time_n averages to only 100 ms.
    let unplugged = state.add_port(api::Direction::Output, api::Kind::Stereo, false);
    state.set_port_output_channels(input, unplugged, api::ChannelMap::AUTO);

    for (channel, name) in ["playback_FL", "playback_FR"].into_iter().enumerate() {
        state.add_graph_link(
            output,
            channel as u32,
            api::Rule::parse(&format!(
                "node.name = \"{PROBE_SINK}\" and port.name = \"{name}\""
            ))?,
        );
    }

    let notify = Arc::new(Wake::new()?);
    let shutdown = Arc::new(Wake::new()?);
    let client = shared.wake_client(notify.clone());
    let audio = thread::Builder::new()
        .name("livemix-latency-probe".to_owned())
        .spawn({
            let shutdown = shutdown.clone();
            move || -> Result<()> {
                let mut backend = super::AudioBackend::new(
                    &shutdown,
                    &notify,
                    &client,
                    Arc::new(crate::network::Engine::default()),
                    crate::audio::Identity::default(),
                    false,
                )?;
                backend.run()
            }
        })?;

    // Keep one playback stream connected throughout every change. Inspect its
    // PipeWire node, rather than trusting the desk's internal latency event.
    let result =
        (|| -> Result<()> {
            anyhow::ensure!(
                wait_until_long(|| probe_node_id("livemix.latency-probe").is_some()),
                "the input device never came up"
            );
            let _player = ProbeChild(
                Command::new("pw-cat")
                    .args([
                        "--playback",
                        "--raw",
                        "--format",
                        "f32",
                        "--rate",
                        "48000",
                        "--channels",
                        "2",
                        "--target",
                        "livemix.latency-probe",
                        "--properties",
                        "node.name=livemix-latency-probe-player",
                        "/dev/zero",
                    ])
                    .spawn()?,
            );

            let expect_range = |min_ns: i64, max_ns: i64| -> Result<()> {
                let mut observed = None;
                let ready = wait_until_long(|| {
                    observed = player_latency();
                    observed
                        .as_ref()
                        .is_some_and(|latency| latency.min_ns == min_ns && latency.max_ns == max_ns)
                });
                anyhow::ensure!(
                    ready,
                    "player expected {min_ns}..{max_ns} ns, got {observed:?}"
                );
                Ok(())
            };
            let expect = |ns| expect_range(ns, ns);
            let toggle = |on| {
                let config = api::GraphConfig {
                    latency_compensation: Some(on),
                    ..api::GraphConfig::default()
                };
                state.set_config(api::GraphConfig::KEY, config.encode().unwrap());
            };

            expect(PROBE_SINK_NS)?;
            if let Some(hold) = std::env::var("LIVEMIX_PROBE_HOLD")
                .ok()
                .and_then(|hold| hold.parse::<u64>().ok())
            {
                thread::sleep(Duration::from_secs(hold));
            }

            for _ in 0..3 {
                toggle(false);
                expect(0)?;
                toggle(true);
                expect(PROBE_SINK_NS)?;
            }

            state.set_port_config(
                unplugged,
                api::ConfigField::Name.key(),
                api::Value::from(String::from("latency unplugged")),
            );
            state.set_port_config(
                unplugged,
                api::ConfigField::Device.key(),
                api::Value::from(true),
            );
            anyhow::ensure!(
                wait_until_long(|| probe_node_id("livemix.latency-unplugged").is_some()),
                "the unplugged output device never came up"
            );
            expect(PROBE_SINK_NS)?;

            state.set_port_output_delay(output, 50);
            expect(PROBE_SINK_NS + 50_000_000)?;
            state.set_port_report_latency(output, Some(false));
            expect(0)?;
            state.set_port_report_latency(output, None);
            expect(PROBE_SINK_NS + 50_000_000)?;
            toggle(false);
            expect(0)?;
            state.set_port_report_latency(output, Some(true));
            expect(PROBE_SINK_NS + 50_000_000)?;
            state.set_port_report_latency(output, None);
            expect(0)?;
            toggle(true);
            expect(PROBE_SINK_NS + 50_000_000)?;

            // The same player also follows a device changing its own latency and
            // a live routing change, without reopening its stream.
            let offset = Command::new("pw-cli")
                .args([
                    "set-param",
                    &id,
                    "Props",
                    "{ latencyOffsetNsec: 300000000 }",
                ])
                .output()?;
            anyhow::ensure!(offset.status.success(), "could not change the sink latency");
            expect(350_000_000)?;
            state.set_port_output_channels(input, output, api::ChannelMap::NONE);
            expect(0)?;
            state.set_port_output_channels(input, output, api::ChannelMap::AUTO);
            expect(350_000_000)?;

            anyhow::ensure!(
                wait_until_long(|| probe_node_id(PROBE_FAST_SINK).is_some()),
                "fast sink missing"
            );
            let fast_id = probe_node_id(PROBE_FAST_SINK).unwrap();
            let offset = Command::new("pw-cli")
                .args([
                    "set-param",
                    &fast_id,
                    "Props",
                    "{ latencyOffsetNsec: 10000000 }",
                ])
                .output()?;
            anyhow::ensure!(offset.status.success(), "fast sink latency failed");
            let previous_links = state
                .graph_links()
                .lock()
                .keys()
                .copied()
                .collect::<std::collections::HashSet<_>>();
            for (channel, name) in ["playback_FL", "playback_FR"].into_iter().enumerate() {
                state.add_graph_link(
                    output,
                    channel as u32,
                    api::Rule::parse(&format!(
                        "node.name = \"{PROBE_FAST_SINK}\" and port.name = \"{name}\""
                    ))?,
                );
            }
            let fast_links = state
                .graph_links()
                .lock()
                .keys()
                .filter(|id| !previous_links.contains(id))
                .copied()
                .collect::<Vec<_>>();
            expect_range(60_000_000, 350_000_000)?;
            let mut selection = api::LatencyConfig::default();
            let save = |config: &api::LatencyConfig| {
                state.set_config(api::LatencyConfig::KEY, config.encode().unwrap())
            };
            selection.set_enabled(PROBE_FAST_SINK, false);
            save(&selection);
            expect(350_000_000)?;
            selection.set_enabled(PROBE_FAST_SINK, true);
            save(&selection);
            expect_range(60_000_000, 350_000_000)?;
            selection.set_active(PROBE_FAST_SINK, false);
            save(&selection);
            expect(350_000_000)?;
            selection.set_active(PROBE_SINK, false);
            save(&selection);
            expect(0)?;
            selection.set_active(PROBE_FAST_SINK, true);
            save(&selection);
            expect(60_000_000)?;
            selection.set_active(PROBE_SINK, true);
            selection.highest = true;
            save(&selection);
            expect(350_000_000)?;
            toggle(false);
            expect(0)?;
            toggle(true);
            expect(350_000_000)?;
            selection.highest = false;
            save(&selection);
            expect_range(60_000_000, 350_000_000)?;

            let auto = |port, enabled| {
                state.set_port_config(
                    port,
                    api::ConfigField::AutoOutputDelay.key(),
                    api::Value::from(enabled),
                )
            };
            let automatic = |port| {
                state
                    .port_latency()
                    .into_iter()
                    .find(|latency| latency.port_id == port)
            };
            auto(output, true);
            selection.highest = true;
            save(&selection);
            anyhow::ensure!(
                wait_until_long(|| automatic(output)
                    .is_some_and(|latency| !latency.automatic_delay_available
                        && latency.automatic_delay_ms == 0.0)),
                "shared output must not apply automatic delay"
            );
            expect(350_000_000)?;
            auto(output, false);
            for link in fast_links {
                state.remove_graph_link(link);
            }
            for (channel, name) in ["playback_FL", "playback_FR"].into_iter().enumerate() {
                state.add_graph_link(
                    unplugged,
                    channel as u32,
                    api::Rule::parse(&format!(
                        "node.name = \"{PROBE_FAST_SINK}\" and port.name = \"{name}\""
                    ))?,
                );
            }
            state.set_port_output_delay(unplugged, 20);
            auto(unplugged, true);
            anyhow::ensure!(
                wait_until_long(|| automatic(unplugged)
                    .is_some_and(|latency| latency.automatic_delay_available
                        && latency.automatic_delay_ms > 250.0)),
                "dedicated output never acquired automatic delay: {:?}",
                automatic(unplugged)
            );
            let aligned = automatic(unplugged).unwrap();
            anyhow::ensure!(
                aligned
                    .stated
                    .is_some_and(|span| (span.max_ns - 320_000_000).abs() < 1000),
                "automatic delay not reported: {aligned:?}"
            );
            state.set_port_output_delay(unplugged, 45);
            anyhow::ensure!(
                wait_until_long(|| automatic(unplugged).is_some_and(|latency| {
                    (latency.automatic_delay_ms - aligned.automatic_delay_ms).abs() < 0.001
                        && latency
                            .stated
                            .is_some_and(|span| (span.max_ns - 345_000_000).abs() < 1000)
                })),
                "manual delay must add to automatic delay without changing its target"
            );
            state.set_port_output_delay(unplugged, 20);
            for _ in 0..3 {
                auto(unplugged, false);
                anyhow::ensure!(
                    wait_until_long(|| automatic(unplugged)
                        .is_some_and(|latency| latency.automatic_delay_ms == 0.0)),
                    "output toggle did not remove automatic delay"
                );
                auto(unplugged, true);
                anyhow::ensure!(
                    wait_until_long(|| automatic(unplugged)
                        .is_some_and(|latency| latency.automatic_delay_ms > 250.0)),
                    "output toggle did not restore automatic delay"
                );
            }
            toggle(false);
            anyhow::ensure!(
                wait_until_long(|| automatic(unplugged)
                    .is_some_and(|latency| latency.automatic_delay_ms == 0.0)),
                "global toggle did not remove automatic delay"
            );
            toggle(true);
            anyhow::ensure!(
                wait_until_long(|| automatic(unplugged)
                    .is_some_and(|latency| latency.automatic_delay_ms > 250.0)),
                "global toggle did not restore automatic delay"
            );
            selection.highest = false;
            save(&selection);
            anyhow::ensure!(
                wait_until_long(|| automatic(unplugged)
                    .is_some_and(|latency| latency.automatic_delay_ms == 0.0)),
                "highest toggle did not remove automatic delay"
            );
            anyhow::ensure!(
                state.ports().lock()[&unplugged].output_delay == 20,
                "automatic mode overwrote manual delay"
            );
            Ok(())
        })();

    shutdown.signal()?;
    audio.join().expect("audio thread panicked")?;
    result
}

struct ProbeChild(std::process::Child);

impl Drop for ProbeChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(musli::Decode)]
struct DumpObject {
    #[musli(default)]
    info: Option<DumpInfo>,
}

#[derive(musli::Decode)]
struct DumpInfo {
    #[musli(default)]
    props: DumpProps,
    #[musli(default)]
    params: DumpParams,
}

#[derive(Default, musli::Decode)]
struct DumpProps {
    #[musli(Text, name = "node.name")]
    #[musli(default)]
    node_name: Option<String>,
}

#[derive(Default, musli::Decode)]
struct DumpParams {
    #[musli(Text, name = "Latency")]
    #[musli(default)]
    latency: Vec<DumpLatency>,
}

#[derive(Debug, musli::Decode)]
struct DumpLatency {
    direction: String,
    #[musli(Text, name = "minNs")]
    min_ns: i64,
    #[musli(Text, name = "maxNs")]
    max_ns: i64,
}

fn player_latency() -> Option<DumpLatency> {
    let dump = Command::new("pw-dump").output().ok()?;
    let objects: Vec<DumpObject> = musli::json::from_slice(&dump.stdout).ok()?;
    objects
        .into_iter()
        .filter_map(|object| object.info)
        .find(|info| info.props.node_name.as_deref() == Some("livemix-latency-probe-player"))?
        .params
        .latency
        .into_iter()
        .find(|latency| latency.direction == "Input")
}

/// A named node's id, as `pw-cli` lists it.
fn probe_node_id(name: &str) -> Option<String> {
    let out = Command::new("pw-cli").args(["ls", "Node"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut id = None;

    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("id ") {
            id = rest.split(',').next().map(str::to_owned);
        }

        if line.contains(&format!("node.name = \"{name}\"")) {
            return id;
        }
    }

    None
}

fn wait_until_long(mut ready: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if ready() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}
