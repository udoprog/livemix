# livemix

Livemix is a low-latency PipeWire mixer with a SQLite configuration store, a
WebSocket API, and a Yew/WASM interface. The project is still in development;
current design decisions take precedence over compatibility with old data.

## Working rules

- Work one task at a time. Inspect the existing code and tests first, and keep
  related layers and documentation in the same change.
- Use repository editing tools (apply_patch for source edits); do not splice
  source with ad-hoc sed, Python, or shell redirection.
- Add focused tests, especially end-to-end tests for user-visible behavior.
  The user runs builds and tests, so do not run expensive Cargo commands unless
  explicitly asked. cargo check and cheap targeted checks are fine.
- Report what changed, what was checked, and what the user should verify. Do not
  add Co-Authored-By or session links to commits.
- Do not stash or discard unexpected edits; assume they belong to the user.
- Keep documentation short and to the point. Do not remove doctests.

## Building and running

A cold build sometimes dies with `rustc interrupted by SIGSEGV` part-way
through a dependency. This is not a stack overflow and `RUST_MIN_STACK` does
not cure it. A cold build crashed with the variable unset and crashed again
with it at 1GiB, and the hint rustc prints alongside the crash is only ever
twice the stack it already has, so following that hint raises the number
forever without ever arriving. Every segfault this machine records, from rustc
and from unrelated programs alike, faults at an address that is a valid one
with a single bit cleared, which puts the fault under the toolchain rather than
in it or in this code. Build again: the crash lands on a different crate each
time and a repeat usually gets through. Do not raise `RUST_MIN_STACK` in
response, and do not read one clean cold build as proof that something was
fixed.

A memtest86+ run on 2026-09-13 found bad memory in this machine, which settles
the cause. Until the memory is replaced, keep working around it: build again,
and if the same command crashes twice in a row, build with
`CARGO_BUILD_JOBS=2`. Fewer jobs use less memory, and on 2026-09-12 that got
builds through where plain retries had not.

## Stored configuration

Older stored formats do not need to remain readable. When changing a stored
model, use a versioned envelope, reject an unsupported version as a whole, log
the problem at load time, and state the dropped formats in the commit. Remove
compatibility code and obsolete fixtures instead of carrying two models.

Missing ordinary settings use their documented defaults. In particular, a
missing MIDI-enabled flag means MIDI is disabled and a missing peer address uses
the normal default. An explicit off value is stored as 0; it is not the same
as a missing key.

## Data model

Keep the main representations of an entity aligned in this order:

1. crates/livemix/migrations/0000-00-00-00-initial.sql (schema)
2. crates/api/src/lib.rs (wire types and events)
3. crates/livemix/src/config.rs (load-time model)
4. crates/livemix/src/shared/shared.rs (authoritative live state)
5. crates/livemix/src/db.rs (persistence operations)

Ports, buses, and DCAs identify strips; settings live in keyed *_config tables.
A missing keyed value is the field's documented sentinel, not Rust's generic
Default. Persist the authoritative struct, not the client-facing setter path.
Add a new keyed setting to its ConfigField, row set, loader, and persistence
writer together.

Rows keep values that are unsafe to default columned: identifiers, endpoints,
foreign keys, direction, and kind. Link settings are in adjacent keyed tables.
Graph-link configuration is one JSON value under its graph-link key; an empty
rule list is written explicitly. Keyed values use api::Value and JSON, with
ValueExt for decoding. Compare numeric meaning or canonical JSON, never raw
Value equality.

The websocket uses a self-describing format (Format::Descriptive; JSON is
available for inspection). Do not reintroduce serde into api, livemix, or web
for this storage path.

## Audio, MIDI, and routing

- Audio width is None, Mono, or Stereo; MIDI is an independent endpoint after
  the audio prefix. Use the audio prefix for audio processing and locate MIDI
  by its endpoint, never by assuming channel zero.
- Graph rules store transport indices. Width changes move the MIDI suffix and
  remove rules for deleted audio channels. Route changes notify clients through
  their route events, not configuration-update events.
- Validate routing against authoritative rules before queue admission. Retire
  queues under the same locks used for admission and preserve pending note-off
  releases until an accumulator accepts them. Connection-owned keys are
  released when that connection goes away.
- The internal Virtual Instrument is a shared MIDI source, not an input strip.
  The backend must continue cycling for releases, synth tails, and meter decay;
  node.always-process is required for internal sources.
- PipeWire MIDI-output deletion retires the original transport first so carried
  events and releases drain. Completion includes returned asynchronous IO slots;
  use the bounded teardown deadline when an endpoint is idle.
- A peer's stream is an accumulator like any other: a tap tracks what it leaves
  sounding across the link, a release its queue refuses is owed and offered
  again, and that debt goes with the tap rather than to whatever replaces it. A
  retiring endpoint's releases are not sent over a tap: they are owed to the
  PipeWire receivers still holding the port's buffers, and the port is going, so
  the tap goes with it on the next reconcile and the far end releases what it
  was left holding once its source stops carrying. Queue admission is still not
  proof of remote consumption, which needs a protocol that has none.
  A stream carries raw MIDI 1.0 and nothing else, because the far end reads it
  back as that and the wire has nowhere to say otherwise: a tap refuses any
  other encoding and counts it lost rather than sending bytes that would be
  read as a status byte and two data bytes.

## DCAs and solo

A DCA carries no signal. Its gain, mute, and solo state are folded into each
assigned strip's AtomicState; it is the only fader-ganging mechanism. Its
available controls are derived from the union of assigned targets' carries.

Solo leaves the normal graph running and substitutes a separate listening mix
at final audio publication. Configured audio-capable monitors own that mix;
ordinary outputs are the fallback. MIDI continues normally. The selected tap's
real fader and mute result is used, and the receiving output chain is not run a
second time. Solo configuration is versioned; retired modes are not migrated.
Exclusive solo is enforced in both server and client state updates.

## Plugins

crates/dsp/src/descriptor.rs is the single parameter table. Adding a parameter
requires the descriptor/index/PARAMS update and a matching api::ConfigField;
otherwise loading a real database can fail at runtime. Resolve shared parameter
meanings in the plugin module and use that resolver in DSP, plots, and displayed
values.

Plugin keys select one source per input (strip, tap, and channel fold). Plugin
taps select destinations (output port or bus). Reject feedback paths. Only
input-port chains may tap to buses because processing order is
read_inputs -> mix_buses -> merge_buses -> deliver_taps -> write_outputs.

Path-switching plugins choose the active path per sample during a crossfade;
only expensive period searches may be latched per block. Keep pending mode
requests and tail declarations alive until transitions finish.

## Crates

api is the wire contract and shared values; midi parses MIDI 1.0 and MCU;
livemix is the server, audio engine, state, and persistence; web is the Yew SPA;
dsp contains plugin descriptors and primitives; cli is livemixctl; e2e contains
browser tests. The remaining crates are mostly PipeWire protocol and platform
foundations. Keep crates/locales because the tooling still generates it.

