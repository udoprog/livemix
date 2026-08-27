# livemix

A live mixing desk: a PipeWire client that draws itself in a browser.

**Read `TODO.md` first.** It holds the working protocol, the item list, and the
reasoning behind decisions that have already been made. This file is the
architecture that does not change item to item.

## Read a comment as a claim, not as a finding

The comments here are unusually good and unusually *explanatory* — they say
**why**, not what. That is what makes them worth reading, and it is also the one
thing to be careful of: **seven of them turned out to be confidently wrong in a
single day**, and each one had stopped somebody looking.

- `ControlStrip` said an internally tagged enum "does not read back" through
  `musli::value`. It does. The shape chosen to dodge that non-existent problem
  is what lost **every MIDI mapping anybody had ever made**.
- `deliver_surfaces` said the cycle drains "one wakeup later". It drains in the
  same loop iteration, microseconds later.
- `value_from_json` said a value written by one and read by the other is the
  same value. Not for enum variants carrying a payload.
- A `line-meter .midi` stylesheet rule was written against a class nothing could
  ever set, and had been dead since it was written.

A comment saying what code *does* is falsified by reading the code beside it. A
comment saying **why** survives being wrong indefinitely, because checking it
means reconstructing an argument rather than reading a line. **Prefer a comment
that points at a test.**

## The audio thread may not take a lock

This shapes the whole control path and is the constraint behind most of its
apparent indirection.

- The cycle **hears** and may lock nothing: it copies into `mixer::Ear` and
  returns.
- `audio::control::deliver_surfaces` **decides**, between cycles, where it can
  read the model — which mappings answer to a message, what a control is worth,
  whether a learn is armed.
- Levels reach a browser the same way: the cycle writes a lock-free cell
  (`mixer::strip`), and `GainSampler` publishes it.

Anything that moves a decision into the cycle is a priority inversion waiting
for a busy desk.

## MIDI arrives per graph quantum, and livemix has one node

- PipeWire hands MIDI to the **process callback**, so arrival is quantised to
  the quantum; each event carries a sample offset, so *timing resolution*
  survives and only latency is lost.
- livemix publishes **one node for the desk** (`Audio/Duplex`, named `livemix`),
  and `reconcile_ears` puts every ear's ports on that same node. **So livemix
  welds its own MIDI and audio into one driver group**, and they share a
  quantum.
- **It is not the only node livemix publishes, and a comment here said it was.**
  `device::open_device` makes a `client-node` per port whose `device` setting is
  on, so the machinery for a port standing on a node of its own already exists
  and already runs. What refuses it to a MIDI port is a *policy* check in
  `shared::Port::set_config` (`ConfigField::Device if self.signal.is_midi()`),
  and the reason given is a media class: a device node exists so the desktop's
  device list can offer the port, and the desktop deals in audio.
  **Driver-group separation is a second, unrelated reason to want a node**, and
  it is the one a control surface has.
- Every MIDI device on a Linux machine arrives as ports *on* a node: the
  sequencer bridge publishes one `Midi-Bridge` and hangs every keyboard off it.
  **A node is a device except when it is a bridge**, and the devices are
  recovered by splitting on `port.group`, named by `port.alias` (which survives
  a replug, where the group does not).

## Two MIDI paths, and only one reaches the monitor

- **Surface role** — messages arrive on an ear, go through
  `SharedState::on_midi_message`, move mappings and fill the traffic window.
- **Port role** — the device is a channel of the desk, mixed on the audio
  thread, and never passes `on_midi_message`. **The traffic window is
  structurally blind to it**, and `MidiRole::Port`'s doc says livemix has *no
  opinion* about what is on such a port — so there is no device to attribute a
  message to.

## What is stored, and how

- One keyed table of `key -> JSON`, `Global` or `Session` scope. **An id lives
  inside its key** (`midi-device[<id>]`), which is what makes stored ids stable
  across a restart.
- **A payload-carrying enum must be internally tagged with named fields.**
  Measured, in `api::stored`'s tests:

  | shape | via `musli::value` | via JSON |
  |---|---|---|
  | externally tagged, any payload | yes | **no** |
  | internally tagged, **named** fields | yes | yes |
  | internally tagged, **tuple** payload | **no** | no |

- `MidiMapping` stores its address as **text** and should keep doing so: every
  row already written holds text, so reading it back structurally would fail
  silently, one row at a time.

## Testing

- **`cargo test --workspace` and unfiltered e2e belong to whoever is
  co-ordinating.** They share one target directory and one lock, and the e2e
  suite wants a Trunk-built `crates/web/dist`.
- The cheapest complete sweep is two commands, not three:
  `cargo test --workspace -j 4 --no-fail-fast && cargo test -p e2e --lib`.
- **e2e builds every application `.without_audio()`.** So no browser test
  touches the real transport — which is why twelve `midi::` tests stayed green
  through a period when MIDI input was entirely dead.
- Fixtures exist for what a browser cannot press: `Setup::graph`,
  `Setup::timings`, `Setup::midi`, `Setup::mapped`, and `Session::send_midi`
  for an arrival *while the run is going*. A meter's level still cannot be
  driven: it is written by the audio thread, and a meter is keyed by a
  `SampleTarget` whose port id is random, so a startup fixture cannot name a
  port the browser has not created yet.
- **A suite is blind to its own erosion.** A deleted assertion, a weakened rig,
  an added `#[ignore]` all sweep *green*. When a diff removes lines from a test,
  say why before it lands.
- **`cargo test -p web` runs the l10n suite**, which scans every key: one bad or
  unasked-for string turns it red. It also enforces prose rules — an em dash in
  a surface string is rejected as "a clause wanting a conjunction".

## Do not run livemix instances

Not to reproduce something, not on a scratch database and a spare port. Write a
test and probe through that. Probing what the *platform* does is different and
encouraged — two `TcpListener`s settling a question in five lines is not
standing up a mixer.
