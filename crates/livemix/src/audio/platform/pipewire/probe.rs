//! The one test that drives a MIDI message through the **real** transport.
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

/// A note-on: channel 1, middle C, velocity 100.
const NOTE_ON: &str = "90 3C 64";
const NOTE_ON_BYTES: [u8; 3] = [0x90, 0x3C, 0x64];

/// How long to keep trying before calling it silence.
const PATIENCE: Duration = Duration::from_secs(20);

/// How often to re-send while waiting.
const RESEND: Duration = Duration::from_millis(250);

/// **A MIDI message sent into the sequencer reaches the desk's ear.**
#[test]
#[ignore = "needs PipeWire, an ALSA sequencer and Midi Through; see this module's docs"]
fn a_message_sent_to_midi_through_reaches_the_ear() -> Result<()> {
    let config = crate::config::Config::new();
    let shared = crate::shared::Shared::from_config(&config)?;
    let state = shared.shared();

    // **A control port, made the way somebody makes one**, which is what makes
    // this a fixture rather than a mock: a MIDI input marked as control, with a
    // rule of its own naming the hardware.
    //
    // `Midi-Bridge` is the single node PipeWire presents the whole ALSA
    // sequencer on, so the *port alias* is what picks one device out of it. A
    // rule matching the node alone would match every MIDI device on the
    // machine.
    //
    // No feedback port beside it: Midi Through has no motors, and livemix
    // writing back into it would be this test hearing its own echo.
    let device = state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Midi);

    crate::shared::midi_testing::own(&state, api::MidiProtocol::Raw, Some(device), None);

    state.graph_links().lock().insert(
        api::GraphLinkId::random(),
        crate::shared::GraphLink {
            port: device,
            channel: 0,
            direction: api::Direction::Input,
            rule: api::Rule::parse(
                "node.name = \"Midi-Bridge\" and port.alias = \"Midi Through:Midi Through Port-0\"",
            )?,
            enabled: true,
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
                    None,
                )?;

                backend.run()
            }
        })?;

    let heard = wait_for_the_note(&shared);

    // Before the assertion, so a failure still leaves the machine as it found
    // it: an audio thread outliving the test holds a node and a port in
    // somebody's graph, and the next run finds them.
    shutdown.signal()?;

    let ran = audio.join().expect("the audio thread panicked");

    // Reported before the delivery assertion because it explains it. A backend
    // that never connected is not evidence about delivery either way, and
    // saying "nothing arrived" would send the reader looking in the wrong half.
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

        // From the start of the run every time rather than from a running
        // cursor: the ring is small and the question is only whether the note is
        // in it at all. Taken fresh each pass because the state is a borrow of
        // the lock rather than a handle to keep.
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
