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
//! Every probe here is ignored by default. All but one start a private
//! PipeWire of their own, with WirePlumber and pipewire-pulse where they need
//! them (see the `testbed` module), and never touch the desktop's daemon; they
//! need those programs and the `pw-*`, `pactl` and `pacat` tools installed:
//!
//! ```text
//! cargo test -p livemix -- --ignored --test-threads=1 audio::platform::pipewire::
//! ```
//!
//! The exception is the MIDI Through probe, which needs the kernel's ALSA
//! sequencer and so runs against the desktop's daemon. It does nothing unless
//! asked for by name with `LIVEMIX_PROBE_DESKTOP` set:
//!
//! ```text
//! LIVEMIX_PROBE_DESKTOP=1 cargo test -p livemix -- --ignored a_message_sent_to_midi_through_reaches_the_ear
//! ```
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

use super::testbed::{Options, Testbed};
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

/// **The anchor is no device and no stream**: it has no media class, so no
/// policy applies to it, and asks to be scheduled with nothing linked, in the
/// desk's groups. It neither drives nor runs asynchronously.
#[test]
fn the_anchor_requests_a_driver_even_without_native_links() {
    for icon in [None, Some("livemix")] {
        let common = super::Common::new(icon.map(str::to_owned));
        let properties = super::anchor_properties(&common);
        assert_eq!(properties.get("node.name"), Some("livemix"));
        assert_eq!(properties.get("media.class"), None);
        assert_eq!(properties.get("media.category"), None);
        assert_eq!(properties.get("media.role"), None);
        assert_eq!(properties.get("node.async"), None);
        assert_eq!(properties.get("node.always-process"), Some("true"));
        assert_eq!(properties.get("node.driver"), None);
        assert_eq!(properties.get("application.name"), Some("livemix"));
        assert_eq!(properties.get("application.id"), Some("livemix"));
        assert_eq!(properties.get("application.icon-name"), icon);

        let group = format!("livemix-{}", std::process::id());
        assert_eq!(properties.get("node.group"), Some(group.as_str()));
        assert_eq!(properties.get("node.link-group"), Some(group.as_str()));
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
#[ignore = "starts a private PipeWire; see the testbed module"]
fn a_virtual_instrument_moves_the_input_meter_without_native_links() -> Result<()> {
    let _bed = Testbed::start(Options::default())?;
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
    if std::env::var_os("LIVEMIX_PROBE_DESKTOP").is_none() {
        eprintln!(
            "skipped: runs against the desktop's daemon; set LIVEMIX_PROBE_DESKTOP to run it"
        );
        return Ok(());
    }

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
            exclusive: false,
            failed: false,
            links_itself: false,
            also_linked: Vec::new(),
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
#[ignore = "starts a private PipeWire with WirePlumber; needs pw-loopback; see the testbed module"]
fn a_sinks_latency_reaches_what_plays_into_the_desk() -> Result<()> {
    let _bed = Testbed::start(Options {
        session_manager: true,
        ..Options::default()
    })?;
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

/// The two null sinks the layout probe plays to and records from.
const LAYOUT_PLAYBACK: &str = "livemix-layout-probe-a";
const LAYOUT_MONITORED: &str = "livemix-layout-probe-b";

/// Where the layout probe's player and recorder are found.
const LAYOUT_PLAYER: &str = "livemix-layout-probe-player";
const LAYOUT_RECORDER: &str = "livemix-layout-probe-recorder";

/// How far apart the layout probe's clicks are, in frames.
const CLICK_EVERY: usize = 4800;

/// **The desk stands in the graph as the node layout says**: a portless
/// anchor, a virtual device per separate-device strip, and a capture or
/// playback stream per other strip, every one of them under
/// one driver and none linked to another. **And it adds no latency**: a click
/// played through a virtual sink and out to a device arrives in the same
/// frame as the same click played to a device directly, and one quantum late
/// once the output side is switched to async while it runs. **A playback
/// stream's volume is its strip's fader**, both ways, applied once.
///
/// Needs only the daemon, so it runs without a session manager; on one
/// without, the null sinks it makes are given their ports here. Set
/// `LIVEMIX_PROBE_HOLD` to a number of seconds to keep the desk up afterwards
/// for `pw-dump` against the [`Testbed`] it runs on.
#[test]
#[ignore = "starts a private PipeWire; see the testbed module"]
fn the_desk_stands_as_its_node_layout_and_adds_no_latency() -> Result<()> {
    let _bed = Testbed::start(Options::default())?;
    let _a = ProbeNode::null_sink(LAYOUT_PLAYBACK)?;
    let _b = ProbeNode::null_sink(LAYOUT_MONITORED)?;

    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();

    let named = |port, name: &str, device: bool| {
        state.set_port_config(
            port,
            api::ConfigField::Name.key(),
            api::Value::from(String::from(name)),
        );
        state.set_port_config(
            port,
            api::ConfigField::Device.key(),
            api::Value::from(device),
        );
    };

    let desk = state.add_port(api::Direction::Input, api::Kind::Mono, false);
    named(desk, "probe desk", true);
    let to_a = state.add_port(api::Direction::Output, api::Kind::Mono, false);
    named(to_a, "probe to a", false);
    state.set_port_output_channels(desk, to_a, api::ChannelMap::AUTO);
    state.add_graph_link(
        to_a,
        0,
        api::Rule::parse(&format!(
            "node.name = \"{LAYOUT_PLAYBACK}\" and port.name = \"playback_MONO\""
        ))?,
    );

    let monitor = state.add_port(api::Direction::Input, api::Kind::Mono, false);
    named(monitor, "probe monitor", false);
    let app = state.add_port(api::Direction::Output, api::Kind::Mono, false);
    named(app, "probe app", true);
    state.set_port_output_channels(monitor, app, api::ChannelMap::AUTO);
    state.add_graph_link(
        monitor,
        0,
        api::Rule::parse(&format!(
            "node.name = \"{LAYOUT_MONITORED}\" and port.name = \"monitor_MONO\""
        ))?,
    );

    let notify = Arc::new(Wake::new()?);
    let shutdown = Arc::new(Wake::new()?);
    let client = shared.wake_client(notify.clone());
    let audio = thread::Builder::new()
        .name("livemix-layout-probe".to_owned())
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

    let result = (|| -> Result<()> {
        let capture = format!("livemix.in.{monitor}");
        let playback = format!("livemix.out.{to_a}");

        let mut dump = Dump::default();

        let ready = wait_until_long(|| {
            dump = Dump::read();
            dump.linked(&playback, LAYOUT_PLAYBACK) && dump.linked(LAYOUT_MONITORED, &capture)
        });

        anyhow::ensure!(ready, "the streams were never linked:\n{dump:#?}");

        let ours = dump.nodes_of_client(&dump.node("livemix").map(|n| n.client()))?;
        let mut names = ours
            .iter()
            .filter_map(|node| node.prop("node.name"))
            .collect::<Vec<_>>();
        names.sort();

        let mut expected = vec![
            "livemix",
            capture.as_str(),
            playback.as_str(),
            "livemix.probe-app",
            "livemix.probe-desk",
        ];
        expected.sort();

        anyhow::ensure!(names == expected, "{names:?}");

        let expect = |name: &str, key: &str, value: Option<&str>| -> Result<()> {
            let node = dump
                .node(name)
                .ok_or_else(|| anyhow::anyhow!("no {name}"))?;
            anyhow::ensure!(
                node.prop(key).as_deref() == value,
                "{name} has {key} = {:?}, not {value:?}",
                node.prop(key)
            );
            Ok(())
        };

        let group = format!("livemix-{}", std::process::id());

        for name in &names {
            expect(name, "node.group", Some(&group))?;
            let link_group = (name.as_str() != capture.as_str()).then_some(group.as_str());
            expect(name, "node.link-group", link_group)?;
            expect(name, "application.name", Some("livemix"))?;
        }

        for name in ["livemix", &capture, "livemix.probe-desk"] {
            expect(name, "node.async", None)?;
        }

        for name in [&playback, "livemix.probe-app"] {
            expect(name, "node.async", Some("false"))?;
        }

        expect("livemix", "media.class", None)?;
        expect("livemix", "node.always-process", Some("true"))?;
        expect(&capture, "media.class", Some("Stream/Input/Audio"))?;
        expect(&capture, "node.description", Some("probe monitor"))?;
        expect(&capture, "media.name", Some("probe monitor"))?;
        expect(&capture, "node.virtual", Some("false"))?;
        expect(&capture, "pulse.corked", Some("false"))?;

        for (node, port) in [
            (capture.as_str(), "input_MONO"),
            (playback.as_str(), "output_MONO"),
            ("livemix.probe-desk", "playback_MONO"),
            ("livemix.probe-app", "capture_MONO"),
        ] {
            anyhow::ensure!(
                dump.port_named(node, port).is_some(),
                "{node} has no port {port}"
            );
        }
        expect(&capture, "stream.monitor", Some("true"))?;
        expect(&capture, "node.autoconnect", Some("false"))?;
        expect(&capture, "node.dont-move", Some("true"))?;
        expect(&playback, "media.class", Some("Stream/Output/Audio"))?;
        expect(&playback, "node.trigger", Some("true"))?;
        expect("livemix.probe-desk", "media.class", Some("Audio/Sink"))?;
        expect("livemix.probe-desk", "node.always-process", Some("true"))?;
        expect("livemix.probe-app", "media.class", Some("Audio/Source"))?;
        expect("livemix.probe-app", "node.trigger", Some("true"))?;

        let ids = ours.iter().map(|node| node.id).collect::<Vec<_>>();

        for link in dump.links() {
            anyhow::ensure!(
                !(ids.contains(&link.output_node) && ids.contains(&link.input_node)),
                "a link joins two of livemix's nodes: {link:?}"
            );
        }

        let mut drivers = Vec::new();

        let one_driver = wait_until_long(|| {
            let dump = Dump::read();
            drivers = names
                .iter()
                .map(|name| dump.node(name).and_then(|node| node.prop("node.driver-id")))
                .collect::<Vec<_>>();
            drivers.iter().all(Option::is_some) && drivers.windows(2).all(|w| w[0] == w[1])
        });

        anyhow::ensure!(one_driver, "not all under one driver: {drivers:?}");

        let offset = click_offset(&dump)?;
        anyhow::ensure!(
            offset == 0,
            "a click through the desk arrived {offset} frames after the same click played \
             directly"
        );

        // The virtual sink has a monitor, as a real sink does, and the source
        // none. It carries what plays into the sink in the same cycle and
        // before the strip's fader.
        let port_prop = |node: &str, port: &str, key: &str| {
            let id = dump.port_named(node, port)?;
            dump.0
                .iter()
                .find(|object| object.id == id)
                .and_then(|object| object.prop(key))
        };

        for (key, value) in [
            ("port.group", "monitor"),
            ("port.monitor", "true"),
            ("port.alias", "probe desk:monitor_MONO"),
            ("audio.channel", "MONO"),
            ("port.direction", "out"),
        ] {
            let found = port_prop("livemix.probe-desk", "monitor_MONO", key);
            anyhow::ensure!(
                found.as_deref() == Some(value),
                "the sink's monitor_MONO has {key} = {found:?}, not {value:?}"
            );
        }

        anyhow::ensure!(
            dump.port("livemix.probe-app", "out", 1).is_none()
                && dump.port("livemix.probe-app", "in", 0).is_none(),
            "a virtual source grew a monitor"
        );

        state.update_state(api::ControlTarget::Port { id: desk }, |update| {
            update.gain = 0.25
        });

        let heard = clicks(&Dump::read(), ("livemix.probe-desk", "monitor_MONO"))?;
        anyhow::ensure!(
            heard.offset == 0,
            "a click on the sink's monitor arrived {} frames after the same click played \
             directly",
            heard.offset
        );
        anyhow::ensure!(
            (heard.through - heard.direct).abs() < 0.02,
            "the sink's monitor carried the click at {} of {}, not before the fader",
            heard.through,
            heard.direct
        );

        state.update_state(api::ControlTarget::Port { id: desk }, |update| {
            update.gain = 1.0
        });

        // Async outputs, switched on while running: the same nodes, now async
        // as well as triggered, keep playing, one quantum late.
        let playback_id = dump.node(&playback).map(|node| node.id);
        let set_async = |on| {
            let config = api::GraphConfig {
                async_outputs: on,
                ..state.graph_config()
            };
            state.set_config(api::GraphConfig::KEY, config.encode().unwrap_or_default());
        };

        for on in [true, false] {
            set_async(on);

            let mut now = Dump::default();
            let switched = wait_until_long(|| {
                now = Dump::read();
                [&playback, "livemix.probe-app"].into_iter().all(|name| {
                    now.node(name)
                        .and_then(|node| node.prop("node.async"))
                        .as_deref()
                        == Some(if on { "true" } else { "false" })
                })
            });
            anyhow::ensure!(switched, "the outputs were not made async = {on}");
            anyhow::ensure!(
                now.node(&playback).map(|node| node.id) == playback_id,
                "switching made the playback stream again"
            );

            let offset = click_offset(&now)?;
            let quantum = i64::from(state.graph_quantum());
            let wanted = if on { quantum } else { 0 };
            anyhow::ensure!(
                offset == wanted,
                "with async outputs {on}, a click arrived {offset} frames late, not {wanted}"
            );
        }

        // The playback stream's volume is its strip's fader, both ways, and
        // the level changes once: half the volume is half the click.
        let fader = || state.ports().lock()[&to_a].control.load();
        let volume = |dump: &Dump| {
            dump.node(&playback)
                .and_then(|node| node.channel_volumes())
                .unwrap_or_default()
        };

        anyhow::ensure!(
            wait_until_long(|| volume(&Dump::read()) == [1.0]),
            "the playback stream never said its volume: {:?}",
            volume(&Dump::read())
        );

        let id = dump
            .node(&playback)
            .map(|node| node.id.to_string())
            .unwrap_or_default();
        Command::new("pw-cli")
            .args(["set-param", &id, "Props", "{ channelVolumes: [ 0.5 ] }"])
            .output()?;

        anyhow::ensure!(
            wait_until_long(|| fader().gain == 0.5),
            "a slider on the stream did not move the fader: {:?}",
            fader()
        );

        let heard = clicks(&Dump::read(), THROUGH_THE_DESK)?;
        anyhow::ensure!(
            (heard.through - 0.5 * heard.direct).abs() < 0.02,
            "at half volume the desk's click came out at {} of {}",
            heard.through,
            heard.direct
        );

        state.update_state(api::ControlTarget::Port { id: to_a }, |update| {
            update.gain = 0.25
        });

        anyhow::ensure!(
            wait_until_long(|| volume(&Dump::read()) == [0.25]),
            "the fader did not move the stream's volume: {:?}",
            volume(&Dump::read())
        );

        Command::new("pw-cli")
            .args(["set-param", &id, "Props", "{ mute: true }"])
            .output()?;

        anyhow::ensure!(
            wait_until_long(|| fader().mute),
            "muting the stream did not mute the strip"
        );

        if let Some(hold) = std::env::var("LIVEMIX_PROBE_HOLD")
            .ok()
            .and_then(|hold| hold.parse::<u64>().ok())
        {
            thread::sleep(Duration::from_secs(hold));
        }

        Ok(())
    })();

    shutdown.signal()?;
    audio.join().expect("audio thread panicked")?;
    result
}

/// The app the target probe plays as, and the sink it would otherwise go to.
const APP_PLAYER: &str = "livemix-app-probe-player";
const APP_SPEAKERS: &str = "livemix-app-probe-speakers";

/// **An app a rule matches is pointed at its strip and linked there once**,
/// by the session manager, rather than linked by livemix beside the link to
/// the default device. A move made elsewhere holds under Suggest and is put
/// back under Enforce, and turning the rule off points the app back at the
/// default device.
///
/// Runs on a [`Testbed`] with WirePlumber, never the desktop's daemon.
#[test]
#[ignore = "starts a private PipeWire with WirePlumber; see the testbed module"]
fn an_app_a_rule_matches_is_pointed_at_its_strip() -> Result<()> {
    let _bed = Testbed::start(Options {
        session_manager: true,
        ..Options::default()
    })?;
    let _speakers = ProbeNode::null_sink(APP_SPEAKERS)?;

    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();

    let strip = state.add_port(api::Direction::Input, api::Kind::Mono, false);
    state.set_port_config(
        strip,
        api::ConfigField::Name.key(),
        api::Value::from(String::from("probe apps")),
    );
    let rule = state
        .add_graph_link_target(
            strip,
            api::LinkTarget::Node {
                layout: api::Layout::Auto,
            },
            api::Rule::parse(&format!("node.name = \"{APP_PLAYER}\""))?,
        )
        .ok_or_else(|| anyhow::anyhow!("no rule"))?;

    let notify = Arc::new(Wake::new()?);
    let shutdown = Arc::new(Wake::new()?);
    let client = shared.wake_client(notify.clone());
    let audio = thread::Builder::new()
        .name("livemix-app-probe".to_owned())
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

    let result = (|| -> Result<()> {
        let capture = super::device::device_node_name(strip, "probe apps");

        anyhow::ensure!(
            wait_until_long(|| Dump::read().node(&capture).is_some()),
            "the strip's device never came up"
        );

        let dir = tempfile::tempdir()?;
        let tone = dir.path().join("tone.raw");
        std::fs::write(&tone, vec![0u8; 48000 * 4 * 60])?;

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
                    "1",
                ])
                .arg("--properties")
                .arg(format!("node.name={APP_PLAYER}"))
                .arg(&tone)
                .spawn()?,
        );

        let only_to = |dump: &Dump, to: &str| {
            let (Some(app), Some(to)) = (dump.node(APP_PLAYER), dump.node(to)) else {
                return false;
            };

            let out = dump
                .links()
                .into_iter()
                .filter(|link| link.output_node == app.id)
                .collect::<Vec<_>>();

            !out.is_empty() && out.iter().all(|link| link.input_node == to.id)
        };

        let settled = |to: &str| {
            let mut dump = Dump::default();
            let ok = wait_until_long(|| {
                dump = Dump::read();
                only_to(&dump, to)
            });
            (ok, dump)
        };

        let (ok, dump) = settled(&capture);
        anyhow::ensure!(
            ok,
            "the app was not linked to the strip alone: {:#?}",
            dump.links()
        );

        let serial =
            |dump: &Dump, name: &str| dump.node(name).and_then(|node| node.prop("object.serial"));
        let app = dump
            .node(APP_PLAYER)
            .map(|node| node.id)
            .unwrap_or_default();
        let ours = serial(&dump, &capture).unwrap_or_default();
        let speakers = serial(&dump, APP_SPEAKERS).unwrap_or_default();

        let target = || {
            let out = Command::new("pw-metadata")
                .args(["-n", "default", &app.to_string(), "target.object"])
                .output()
                .ok()?;
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            let line = text
                .lines()
                .find(|line| line.contains("key:'target.object'"))?;
            let value = line.split("value:'").nth(1)?;
            Some(value.split('\'').next()?.to_owned())
        };

        anyhow::ensure!(
            target().as_deref() == Some(ours.as_str()),
            "the app's target is {:?}, not the strip's {ours}",
            target()
        );

        let move_to_speakers = || {
            Command::new("pw-metadata")
                .args([
                    "-n",
                    "default",
                    &app.to_string(),
                    "target.object",
                    &speakers,
                    "Spa:Id",
                ])
                .output()
        };

        move_to_speakers()?;
        let (ok, _) = settled(APP_SPEAKERS);
        anyhow::ensure!(ok, "the app did not move to the speakers");
        thread::sleep(super::targets::TARGET_GRACE * 2);
        anyhow::ensure!(
            only_to(&Dump::read(), APP_SPEAKERS),
            "under Suggest, the move did not hold"
        );

        state.set_port_config(
            strip,
            api::ConfigField::AppHold.key(),
            api::AppHold::Enforce.to_value(),
        );

        let (ok, _) = settled(&capture);
        anyhow::ensure!(ok, "under Enforce, the app was not pointed back");

        move_to_speakers()?;
        thread::sleep(Duration::from_millis(500));
        let (ok, _) = settled(&capture);
        anyhow::ensure!(ok, "under Enforce, a move was not undone");

        state.set_graph_link_enabled(rule, false);

        let (ok, dump) = settled(APP_SPEAKERS);
        anyhow::ensure!(
            ok,
            "turning the rule off did not send the app back: {:#?}",
            dump.links()
        );
        anyhow::ensure!(
            target().is_none(),
            "the app's target was left: {:?}",
            target()
        );

        Ok(())
    })();

    shutdown.signal()?;
    audio.join().expect("audio thread panicked")?;
    result
}

/// The sink that appears mid-probe so WirePlumber rescans its links.
const APP_RESCAN: &str = "livemix-app-probe-rescan";

/// **An exclusive rule keeps an app it cannot move to itself alone.** A strip
/// that is not a virtual device cannot take an app, so livemix links the app
/// directly and the session manager keeps it on the default device too: the
/// rule reports the second place and why. Made exclusive, the rule takes the
/// session manager's link down, and takes it down again after a rescan
/// links it back. Once the strip is a device the app is moved there instead,
/// and the session manager's link into the strip is left standing.
///
/// Runs on a [`Testbed`] with WirePlumber, never the desktop's daemon.
#[test]
#[ignore = "starts a private PipeWire with WirePlumber; see the testbed module"]
fn an_exclusive_rule_takes_down_the_session_managers_links() -> Result<()> {
    let _bed = Testbed::start(Options {
        session_manager: true,
        ..Options::default()
    })?;
    let _speakers = ProbeNode::null_sink(APP_SPEAKERS)?;

    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();

    let strip = state.add_port(api::Direction::Input, api::Kind::Mono, false);
    state.set_port_config(
        strip,
        api::ConfigField::Name.key(),
        api::Value::from(String::from("probe exclusive")),
    );
    state.set_port_config(
        strip,
        api::ConfigField::Device.key(),
        api::Value::from(false),
    );
    let rule = state
        .add_graph_link_target(
            strip,
            api::LinkTarget::Node {
                layout: api::Layout::Auto,
            },
            api::Rule::parse(&format!("node.name = \"{APP_PLAYER}\""))?,
        )
        .ok_or_else(|| anyhow::anyhow!("no rule"))?;

    let notify = Arc::new(Wake::new()?);
    let shutdown = Arc::new(Wake::new()?);
    let client = shared.wake_client(notify.clone());
    let audio = thread::Builder::new()
        .name("livemix-exclusive-probe".to_owned())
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

    let result = (|| -> Result<()> {
        let dir = tempfile::tempdir()?;
        let tone = dir.path().join("tone.raw");
        std::fs::write(&tone, vec![0u8; 48000 * 4 * 60])?;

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
                    "1",
                ])
                .arg("--properties")
                .arg(format!("node.name={APP_PLAYER}"))
                .arg(&tone)
                .spawn()?,
        );

        let elsewhere = |dump: &Dump| {
            let Some(app) = dump.node(APP_PLAYER) else {
                return (false, false);
            };

            let speakers = dump.node(APP_SPEAKERS).map(|node| node.id);
            let out = dump
                .links()
                .into_iter()
                .filter(|link| link.output_node == app.id)
                .collect::<Vec<_>>();

            let to_speakers = out.iter().any(|link| Some(link.input_node) == speakers);
            let to_strip = out.iter().any(|link| Some(link.input_node) != speakers);
            (to_strip, to_speakers)
        };

        let also = || {
            state
                .graph_links()
                .lock()
                .get(&rule)
                .map(|gl| gl.also_linked.clone())
                .unwrap_or_default()
        };

        let mut dump = Dump::default();
        anyhow::ensure!(
            wait_until_long(|| {
                dump = Dump::read();
                elsewhere(&dump) == (true, true)
            }),
            "the app was not linked to both the strip and the speakers: {:#?}",
            dump.links()
        );

        let speakers = dump
            .node(APP_SPEAKERS)
            .map(|node| api::GlobalId::new(node.id))
            .ok_or_else(|| anyhow::anyhow!("no speakers"))?;

        anyhow::ensure!(
            wait_until_long(|| {
                also().iter().any(|a| {
                    a.elsewhere == [api::Elsewhere::Node { node: speakers }]
                        && a.unmoved == Some(api::Unmoved::NotDevice)
                })
            }),
            "the rule did not report the speakers: {:?}",
            also()
        );

        state.set_graph_link_exclusive(rule, true);

        anyhow::ensure!(
            wait_until_long(|| {
                dump = Dump::read();
                elsewhere(&dump) == (true, false)
            }),
            "the exclusive rule left the speakers linked: {:#?}",
            dump.links()
        );
        anyhow::ensure!(
            wait_until_long(|| also().is_empty()),
            "the rule still reports: {:?}",
            also()
        );

        let _rescan = ProbeNode::null_sink(APP_RESCAN)?;
        thread::sleep(Duration::from_secs(1));

        anyhow::ensure!(
            wait_until_long(|| {
                dump = Dump::read();
                elsewhere(&dump) == (true, false)
            }),
            "after a rescan the speakers stayed linked: {:#?}",
            dump.links()
        );

        state.set_port_config(
            strip,
            api::ConfigField::Device.key(),
            api::Value::from(true),
        );

        let capture = super::device::device_node_name(strip, "probe exclusive");
        let only_to_strip = |dump: &Dump| {
            let (Some(app), Some(to)) = (dump.node(APP_PLAYER), dump.node(&capture)) else {
                return false;
            };

            let out = dump
                .links()
                .into_iter()
                .filter(|link| link.output_node == app.id)
                .collect::<Vec<_>>();

            !out.is_empty() && out.iter().all(|link| link.input_node == to.id)
        };

        anyhow::ensure!(
            wait_until_long(|| {
                dump = Dump::read();
                only_to_strip(&dump)
            }),
            "the app was not moved to the strip's device: {:#?}",
            dump.links()
        );

        thread::sleep(super::targets::TARGET_GRACE * 2);
        dump = Dump::read();
        anyhow::ensure!(
            only_to_strip(&dump),
            "the app's link into its own strip did not stand: {:#?}",
            dump.links()
        );

        Ok(())
    })();

    shutdown.signal()?;
    audio.join().expect("audio thread panicked")?;
    result
}

/// The PulseAudio app the pulse probe plays as, and the sink standing in for
/// the default device.
const PULSE_PLAYER: &str = "livemix-pulse-probe-player";
const PULSE_SPEAKERS: &str = "livemix-pulse-probe-speakers";

/// **A PulseAudio app a rule points at a strip gets its stream, every time.**
/// pipewire-pulse completes a new playback stream only once it is linked to a
/// sink, and the session manager restores the target livemix wrote for the
/// app for its next stream. A strip is a virtual device, a sink, so the second
/// stream, created straight on the restored target, must be created at once
/// and play into the strip.
#[test]
#[ignore = "starts a private PipeWire with WirePlumber and pipewire-pulse; needs pacat"]
fn a_pulse_app_pointed_at_a_strip_gets_its_stream() -> Result<()> {
    let bed = Testbed::start(Options {
        session_manager: true,
        pulse: true,
        sinks: vec![PULSE_SPEAKERS],
    })?;

    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();

    let strip = state.add_port(api::Direction::Input, api::Kind::Stereo, false);
    state.set_port_config(
        strip,
        api::ConfigField::Name.key(),
        api::Value::from(String::from("probe pulse")),
    );
    state
        .add_graph_link_target(
            strip,
            api::LinkTarget::Node {
                layout: api::Layout::Auto,
            },
            api::Rule::parse(&format!("node.name = \"{PULSE_PLAYER}\""))?,
        )
        .ok_or_else(|| anyhow::anyhow!("no rule"))?;

    let notify = Arc::new(Wake::new()?);
    let shutdown = Arc::new(Wake::new()?);
    let client = shared.wake_client(notify.clone());
    let audio = thread::Builder::new()
        .name("livemix-pulse-probe".to_owned())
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

    let result = (|| -> Result<()> {
        let device = super::device::device_node_name(strip, "probe pulse");

        anyhow::ensure!(
            wait_until_long(|| Dump::read().node(&device).is_some()),
            "the strip's device never came up"
        );

        let tone = bed.as_ref().join("silence.raw");
        std::fs::write(&tone, vec![0u8; 48000 * 8 * 60])?;

        let play = |n: usize| -> Result<(ProbeChild, std::path::PathBuf)> {
            let said = bed.as_ref().join(format!("pacat-{n}.log"));
            let child = Command::new("pacat")
                .args(["--verbose", "--playback", "--raw", "--format=float32le"])
                .args(["--rate=48000", "--channels=2"])
                .arg(format!("--client-name={PULSE_PLAYER}"))
                .arg(&tone)
                .stdout(std::fs::File::create(&said)?)
                .stderr(std::fs::File::create(said.with_extension("err"))?)
                .spawn()?;
            Ok((ProbeChild(child), said))
        };

        let created = |said: &std::path::Path| {
            let until = Instant::now() + Duration::from_secs(5);

            loop {
                let text = std::fs::read_to_string(said).unwrap_or_default()
                    + &std::fs::read_to_string(said.with_extension("err")).unwrap_or_default();

                if text.contains("Stream successfully created") {
                    return true;
                }

                if Instant::now() > until {
                    return false;
                }

                thread::sleep(Duration::from_millis(50));
            }
        };

        let only_to_strip = || {
            wait_until_long(|| {
                let dump = Dump::read();
                let (Some(app), Some(to)) = (dump.node(PULSE_PLAYER), dump.node(&device)) else {
                    return false;
                };
                let out = dump
                    .links()
                    .into_iter()
                    .filter(|link| link.output_node == app.id)
                    .collect::<Vec<_>>();
                !out.is_empty() && out.iter().all(|link| link.input_node == to.id)
            })
        };

        let (first, said) = play(1)?;
        anyhow::ensure!(created(&said), "the first stream was not created");
        anyhow::ensure!(only_to_strip(), "the first stream never reached the strip");
        drop(first);

        let (_second, said) = play(2)?;
        anyhow::ensure!(
            created(&said),
            "the second stream, on the target the session manager restored, was not created:\n{}",
            std::fs::read_to_string(said.with_extension("err")).unwrap_or_default()
        );
        anyhow::ensure!(only_to_strip(), "the second stream never reached the strip");
        Ok(())
    })();

    shutdown.signal()?;
    audio.join().expect("audio thread panicked")?;
    result
}

/// **A restart keeps each virtual device's own fader and mute**: WirePlumber
/// must not save or restore `Props` onto livemix's virtual devices. Without
/// `state.restore-props = false`, every virtual device of a direction shares
/// the key `Audio/Source:application.id:livemix` (or `Audio/Sink:...`) in
/// WirePlumber's stream-properties state, so muting one output mutes every
/// output on the next start.
#[test]
#[ignore = "starts a private PipeWire with WirePlumber"]
fn a_restart_does_not_restore_muted_device_props_onto_other_strips() -> Result<()> {
    let _bed = Testbed::start(Options {
        session_manager: true,
        pulse: false,
        sinks: Vec::new(),
    })?;

    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )?;
    let state = shared.shared();

    let live_out = state.add_port(api::Direction::Output, api::Kind::Stereo, false);
    state.set_port_config(
        live_out,
        api::ConfigField::Name.key(),
        api::Value::from(String::from("probe live out")),
    );
    state.update_state(api::ControlTarget::Port { id: live_out }, |update| {
        update.gain = 0.75;
        update.mute = false;
    });

    let muted_out = state.add_port(api::Direction::Output, api::Kind::Stereo, false);
    state.set_port_config(
        muted_out,
        api::ConfigField::Name.key(),
        api::Value::from(String::from("probe muted out")),
    );
    state.update_state(api::ControlTarget::Port { id: muted_out }, |update| {
        update.gain = 0.5;
        update.mute = false;
    });

    let live_name = super::device::device_node_name(live_out, "probe live out");
    let muted_name = super::device::device_node_name(muted_out, "probe muted out");

    let run_once = |after_up: &dyn Fn() -> Result<()>| -> Result<()> {
        let notify = Arc::new(Wake::new()?);
        let shutdown = Arc::new(Wake::new()?);
        let client = shared.wake_client(notify.clone());
        let audio = thread::Builder::new()
            .name("livemix-restart-probe".to_owned())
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

        let result = (|| -> Result<()> {
            anyhow::ensure!(
                wait_until_long(|| {
                    let dump = Dump::read();
                    dump.node(&live_name).is_some() && dump.node(&muted_name).is_some()
                }),
                "the output devices never came up"
            );
            after_up()
        })();

        shutdown.signal()?;
        audio.join().expect("audio thread panicked")?;
        result
    };

    // First run: mute one output while running so WirePlumber observes its
    // Props change (and would save mute=true under the shared application.id
    // key if restore-props were enabled).
    run_once(&|| {
        state.update_state(api::ControlTarget::Port { id: muted_out }, |update| {
            update.mute = true;
        });
        thread::sleep(Duration::from_millis(300));
        Ok(())
    })?;

    anyhow::ensure!(
        wait_until_long(|| {
            let dump = Dump::read();
            dump.node(&live_name).is_none() && dump.node(&muted_name).is_none()
        }),
        "the output devices did not disappear on shutdown"
    );

    // Second run: restart against the same WirePlumber; the unmuted output
    // must keep its own state and not inherit the muted one's Props.
    run_once(&|| {
        thread::sleep(Duration::from_millis(500));

        let live = state.ports().lock()[&live_out].control.load();
        anyhow::ensure!(
            !live.mute && (live.gain - 0.75).abs() < 1e-4,
            "the unmuted output changed on restart: {live:?}"
        );

        let muted = state.ports().lock()[&muted_out].control.load();
        anyhow::ensure!(
            muted.mute && (muted.gain - 0.5).abs() < 1e-4,
            "the muted output changed on restart: {muted:?}"
        );

        Ok(())
    })?;

    Ok(())
}

/// Play a click train both through the desk and directly, record both, and
/// answer how many frames later the desk's copy arrived.
fn click_offset(dump: &Dump) -> Result<i64> {
    Ok(clicks(dump, THROUGH_THE_DESK)?.offset)
}

/// Where the click probe records the desk's copy from: what the desk played
/// out to the first null sink, heard on that sink's monitor.
const THROUGH_THE_DESK: (&str, &str) = (LAYOUT_PLAYBACK, "monitor_MONO");

/// What the click probe heard: how late the desk's copy was, and how loud
/// each copy came out.
struct Heard {
    offset: i64,
    through: f32,
    direct: f32,
}

/// See [`click_offset`]. `through` is the port the desk's copy is recorded
/// from, by node and port name.
fn clicks(dump: &Dump, through: (&str, &str)) -> Result<Heard> {
    let dir = tempfile::tempdir()?;
    let clicks = dir.path().join("clicks.raw");
    let recorded = dir.path().join("recorded.raw");

    let mut samples = vec![0.0f32; CLICK_EVERY * 40];

    for at in (CLICK_EVERY / 2..samples.len()).step_by(CLICK_EVERY) {
        samples[at] = 1.0;
    }

    std::fs::write(
        &clicks,
        samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect::<Vec<_>>(),
    )?;

    let _recorder = ProbeChild(
        Command::new("pw-record")
            .args([
                "--raw",
                "--format",
                "f32",
                "--rate",
                "48000",
                "--channels",
                "2",
            ])
            .arg("--properties")
            .arg(format!(
                "node.name={LAYOUT_RECORDER} node.autoconnect=false"
            ))
            .arg(&recorded)
            .spawn()?,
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
                "1",
            ])
            .arg("--properties")
            .arg(format!("node.name={LAYOUT_PLAYER} node.autoconnect=false"))
            .arg(&clicks)
            .spawn()?,
    );

    for (name, config) in [
        (
            LAYOUT_PLAYER,
            "{ direction: Output, mode: dsp, format: { mediaType: audio, mediaSubtype: raw, \
             format: F32P, rate: 48000, channels: 1, position: [ MONO ] } }",
        ),
        (
            LAYOUT_RECORDER,
            "{ direction: Input, mode: dsp, format: { mediaType: audio, mediaSubtype: raw, \
             format: F32P, rate: 48000, channels: 2, position: [ FL FR ] } }",
        ),
    ] {
        anyhow::ensure!(
            wait_until_long(|| probe_node_id(name).is_some()),
            "{name} never came up"
        );

        // A session manager configures a stream's ports; without one, this
        // does. With one, it is the same configuration again.
        let id = probe_node_id(name).unwrap_or_default();
        Command::new("pw-cli")
            .args(["set-param", &id, "PortConfig", config])
            .output()?;
    }

    let mut now = dump.clone();

    anyhow::ensure!(
        wait_until_long(|| {
            now = Dump::read();
            now.port(LAYOUT_PLAYER, "out", 0).is_some()
                && now.port(LAYOUT_RECORDER, "in", 1).is_some()
        }),
        "the player and recorder never came up"
    );

    let link = |from: (&str, &str, usize), to: (&str, &str, usize)| -> Result<()> {
        let (Some(from), Some(to)) = (now.port(from.0, from.1, from.2), now.port(to.0, to.1, to.2))
        else {
            anyhow::bail!("no ports to link {from:?} to {to:?}");
        };

        let out = Command::new("pw-link")
            .args([from.to_string(), to.to_string()])
            .output()?;
        anyhow::ensure!(out.status.success(), "pw-link {from} {to} failed");
        Ok(())
    };

    let (Some(left), Some(right)) = (
        now.port_named(LAYOUT_RECORDER, "input_FL"),
        now.port_named(LAYOUT_RECORDER, "input_FR"),
    ) else {
        anyhow::bail!("the recorder has no input_FL and input_FR");
    };

    let Some(source) = now.port_named(through.0, through.1) else {
        anyhow::bail!("{} has no port {}", through.0, through.1);
    };

    let out = Command::new("pw-link")
        .args([source.to_string(), left.to_string()])
        .output()?;
    anyhow::ensure!(out.status.success(), "pw-link {source} {left} failed");

    let link_to = |from: (&str, &str, usize), to: u32| -> Result<()> {
        let Some(from) = now.port(from.0, from.1, from.2) else {
            anyhow::bail!("no port to link {from:?} from");
        };

        let out = Command::new("pw-link")
            .args([from.to_string(), to.to_string()])
            .output()?;
        anyhow::ensure!(out.status.success(), "pw-link {from} {to} failed");
        Ok(())
    };

    link_to((LAYOUT_MONITORED, "out", 0), right)?;
    link((LAYOUT_PLAYER, "out", 0), ("livemix.probe-desk", "in", 0))?;
    link((LAYOUT_PLAYER, "out", 0), (LAYOUT_MONITORED, "in", 0))?;

    thread::sleep(Duration::from_secs(3));
    drop(_player);
    drop(_recorder);

    let bytes = std::fs::read(&recorded)?;
    let frames = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|frame| {
            let left = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
            let right = f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
            (left, right)
        })
        .collect::<Vec<_>>();

    let edges = |channel: fn(&(f32, f32)) -> f32| {
        frames
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| channel(&pair[0]) <= 0.25 && channel(&pair[1]) > 0.25)
            .map(|(at, _)| at as i64 + 1)
            .collect::<Vec<_>>()
    };

    let through = edges(|frame| frame.0);
    let direct = edges(|frame| frame.1);

    anyhow::ensure!(
        through.len() >= 5 && direct.len() >= 5,
        "too few clicks arrived: {} through the desk, {} directly",
        through.len(),
        direct.len()
    );

    let mut offsets = through
        .iter()
        .filter_map(|&at| {
            direct
                .iter()
                .map(|&direct| at - direct)
                .filter(|offset| offset.abs() < CLICK_EVERY as i64 / 2)
                .min_by_key(|offset| offset.abs())
        })
        .collect::<Vec<_>>();

    offsets.sort();
    anyhow::ensure!(!offsets.is_empty(), "no click was heard both ways");

    // The second half only, once any fader has settled.
    let settled = &frames[frames.len() / 2..];

    Ok(Heard {
        offset: offsets[offsets.len() / 2],
        through: settled.iter().map(|frame| frame.0).fold(0.0, f32::max),
        direct: settled.iter().map(|frame| frame.1).fold(0.0, f32::max),
    })
}

/// A node the probe made with `pw-cli`, destroyed again when it is dropped.
struct ProbeNode(String);

impl ProbeNode {
    /// A mono null sink with a monitor, its ports given to it here in case no
    /// session manager is running to do it.
    fn null_sink(name: &str) -> Result<Self> {
        let made = Command::new("pw-cli")
            .args([
                "create-node",
                "adapter",
                &format!(
                    "{{ factory.name=support.null-audio-sink node.name={name} \
                     media.class=Audio/Sink audio.position=[MONO] object.linger=true \
                     monitor.passthrough=true }}"
                ),
            ])
            .output()?;
        anyhow::ensure!(made.status.success(), "could not make {name}");
        anyhow::ensure!(
            wait_until_long(|| probe_node_id(name).is_some()),
            "{name} never came up"
        );
        let id = probe_node_id(name).unwrap_or_default();

        let _ = Command::new("pw-cli")
            .args([
                "set-param",
                &id,
                "PortConfig",
                "{ direction: Input, mode: dsp, monitor: true, format: { mediaType: audio, \
                 mediaSubtype: raw, format: F32P, rate: 48000, channels: 1, position: [ MONO ] } }",
            ])
            .output()?;

        Ok(Self(id))
    }
}

impl Drop for ProbeNode {
    fn drop(&mut self) {
        let _ = Command::new("pw-cli").args(["destroy", &self.0]).output();
    }
}

/// What `pw-dump` says, kept to what the layout probe reads.
#[derive(Debug, Default, Clone)]
struct Dump(Vec<Object>);

#[derive(Debug, Clone, musli::Decode)]
struct Object {
    id: u32,
    #[musli(Text, name = "type")]
    kind: String,
    #[musli(default)]
    info: Option<ObjectInfo>,
}

#[derive(Debug, Clone, musli::Decode)]
struct ObjectInfo {
    #[musli(default)]
    props: std::collections::BTreeMap<String, api::Value>,
    #[musli(default)]
    params: std::collections::BTreeMap<String, api::Value>,
    #[musli(Text, name = "output-node-id")]
    #[musli(default)]
    output_node: Option<u32>,
    #[musli(Text, name = "input-node-id")]
    #[musli(default)]
    input_node: Option<u32>,
    #[musli(Text, name = "output-port-id")]
    #[musli(default)]
    output_port: Option<u32>,
    #[musli(Text, name = "input-port-id")]
    #[musli(default)]
    input_port: Option<u32>,
}

#[derive(Debug)]
#[allow(dead_code, reason = "read through Debug when a probe fails")]
struct Link {
    output_node: u32,
    output_port: u32,
    input_node: u32,
    input_port: u32,
}

impl Object {
    /// A property as text, whatever JSON type `pw-dump` wrote it as.
    fn prop(&self, key: &str) -> Option<String> {
        use api::ValueExt;

        let value = self.info.as_ref()?.props.get(key)?;
        value
            .as_str()
            .map(String::from)
            .or_else(|| value.as_bool().map(|b| b.to_string()))
            .or_else(|| value.to_i64().map(|n| n.to_string()))
    }

    /// The `channelVolumes` of the Props a node states.
    fn channel_volumes(&self) -> Option<Vec<f32>> {
        use api::ValueExt;

        #[derive(musli::Decode)]
        struct Props {
            #[musli(Text, name = "channelVolumes")]
            #[musli(default)]
            volumes: Vec<f32>,
        }

        let props: Vec<Props> = self.info.as_ref()?.params.get("Props")?.decode()?;
        props
            .into_iter()
            .map(|props| props.volumes)
            .find(|v| !v.is_empty())
    }

    fn client(&self) -> Option<String> {
        self.prop("client.id")
    }
}

impl Dump {
    fn read() -> Self {
        let Ok(dump) = Command::new("pw-dump").output() else {
            return Self::default();
        };

        Self(musli::json::from_slice(&dump.stdout).unwrap_or_default())
    }

    fn node(&self, name: &str) -> Option<&Object> {
        self.0.iter().find(|object| {
            object.kind.ends_with(":Node") && object.prop("node.name").as_deref() == Some(name)
        })
    }

    fn nodes_of_client(&self, client: &Option<Option<String>>) -> Result<Vec<&Object>> {
        let Some(Some(client)) = client else {
            anyhow::bail!("livemix has no client");
        };

        Ok(self
            .0
            .iter()
            .filter(|object| {
                object.kind.ends_with(":Node") && object.client().as_ref() == Some(client)
            })
            .collect())
    }

    /// The `index`th port of one direction of a named node, by its id.
    fn port(&self, node: &str, direction: &str, index: usize) -> Option<u32> {
        let node = self.node(node)?.id.to_string();
        let mut ports = self
            .0
            .iter()
            .filter(|object| {
                object.kind.ends_with(":Port")
                    && object.prop("node.id").as_deref() == Some(node.as_str())
                    && object.prop("port.direction").as_deref() == Some(direction)
            })
            .map(|object| object.id)
            .collect::<Vec<_>>();
        ports.sort();
        ports.get(index).copied()
    }

    /// A named node's port, by its `port.name`.
    fn port_named(&self, node: &str, name: &str) -> Option<u32> {
        let node = self.node(node)?.id.to_string();
        self.0
            .iter()
            .find(|object| {
                object.kind.ends_with(":Port")
                    && object.prop("node.id").as_deref() == Some(node.as_str())
                    && object.prop("port.name").as_deref() == Some(name)
            })
            .map(|object| object.id)
    }

    fn links(&self) -> Vec<Link> {
        self.0
            .iter()
            .filter(|object| object.kind.ends_with(":Link"))
            .filter_map(|object| {
                let info = object.info.as_ref()?;
                Some(Link {
                    output_node: info.output_node?,
                    output_port: info.output_port?,
                    input_node: info.input_node?,
                    input_port: info.input_port?,
                })
            })
            .collect()
    }

    /// Whether a link runs from the named node to the other.
    fn linked(&self, from: &str, to: &str) -> bool {
        let (Some(from), Some(to)) = (self.node(from), self.node(to)) else {
            return false;
        };

        self.links()
            .iter()
            .any(|link| link.output_node == from.id && link.input_node == to.id)
    }
}
