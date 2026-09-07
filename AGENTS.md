# livemix

A low-latency PipeWire mixer: a realtime audio engine, a SQLite-backed
configuration store, a websocket API, and a Yew (WASM) mixing surface.

`.github/copilot-instructions.md` predates several refactors and is stale.
Prefer this file.

**The user runs the builds and the tests. Do not invoke expensive `cargo`
commands; `check` is fine.** Report what you changed and let them verify. An
explicit instruction from the user overrides this.

## Claude.md

**There is no line budget.** There was one — 1200 lines — and it bought nothing:
what it actually pressured was the *reasons*, which are the only thing here a
`grep` cannot recover, while the restatements it was meant to squeeze out are
cheap to spot on their own terms. Length is not the problem; a paragraph that
says what the code says is, at any length.

**Lose wording before reasons.** What is worth keeping here is the *why* behind a
non-obvious decision — the thing a `grep` cannot answer. A restatement of what
the code plainly says is the first thing to go.

**Do not document fields and variants.** Document the *type* that carries them,
briefly and to the point. How a field is used is answerable by reading its call
sites, and that answer is better than a doc comment because it cannot go stale.
A doc on every field of a three-field struct is the shape to watch for.

The exception is a field whose meaning is genuinely not recoverable from its
name and its uses — a unit, a sentinel, an invariant another field depends on.
That is rare; treat reaching for it as a signal the name is wrong.

## Workflow

Implement tasks logically one by one, and where applicable add a test -
especially e2e tests. When done run targeted tests to save on resources and when
they pass, add a simple commit describing what was added. Don't add a
Co-Authored-By, do not link to a Claude-Session. Once an element is done and
commited (or rejected by you) check it off the list. Do not stash to investigate
if something has changed, instead assume I've edited it in place.

**Overhauling is allowed, destructively, data models included.** From the
user: this project is in development, so do not contort a design to preserve a
stored shape or an existing seam - if the right answer is a different model,
change the model. Two things that does *not* excuse: leaving the tree
half-converted, and being surprised by the tests. There are a great many of them
and a model change means fixing them, which is part of the work rather than an
obstacle to it.

**So backwards compatibility is not a goal, and nothing has to read what an
older build wrote.** Restated by the user 2026-09-03, and it is the same
decision as *stored setups are dropped, not migrated*: a version bumps and old
rows read as nothing. This desk has cost its user their mappings three times and
that is accepted rather than regretted - **the shape being right is worth more
than the rows being kept** while the project is in progress.

What that permits, and what it does not:

- **A version envelope is how a shape is dropped**, not how one is kept. Bump
  it, let the old row read as nothing, and say in the commit what stopped
  reading. An additive field that defaults is ordinary and costs nothing.
- **A design bent to fit a row that was already written is the thing to undo.**
  A field stored inverted, a parser carrying a second spelling, a fixture that
  exists so a test can write a retired vintage - each of those is weight, and
  the kanban board's *Compatibility weight to drop* is where they are being
  taken off.
- **Silence is the failure to avoid.** Where an old row cannot be read, it must
  fail loudly enough to be seen at load rather than one row at a time; that is
  what the version check buys and why it is preferred to reading both spellings.
- **A default for a missing field is not weight, and stays.** Settled by the
  user 2026-09-03, over the six in `api` that let a setting written by an older
  build still load - a port with no `midi_enabled` has MIDI off, a peer row
  written before there was an address to store, and four more. A missing field
  wanting an answer is ordinary and twists nothing; it is a different thing from
  a design bent to fit a row already written, which is what the list above is
  for. **Do not re-file them.**

**Edit source with the editing tools, not with inline scripts.** A `sed` over a
source file is how a splice lands on the wrong match; see *Anchor a splice on
text that appears once*.

## Crates

| Crate | What it is |
| --- | --- |
| `api` | The wire contract: endpoints via `musli_web::api::define!`, plus shared value types (`PortId`, `BusId`, `Kind`, `Insertion`, `ChannelMap`, `Channel`, `Direction`, `Color`) and their `sqll` column impls. |
| `midi` | What a MIDI message says, and what a controller means by it: the MIDI 1.0 reader, the Mackie Control note table, and what a mixer does with the number. `api` restates all of it, so `api::McuControl` and the rest still resolve. |
| `livemix` | The server: audio backend, shared state, persistence, websocket handler. |
| `web` | The Yew SPA. |
| `client`, `protocol`, `pod`, `pod-macros`, `system`, `zerocopy` | PipeWire protocol, POD encoding, polling. Foundational; rarely touched. |
| `dsp` | Plugin descriptors and DSP primitives. |
| `systray` | The tray icon and its per-platform backends. |
| `autostart` | Starting with the desktop session, per platform. |
| `instance` | One livemix per session, and the D-Bus activation that reaches it. |
| `browser` | Opening the web UI. |
| `realtime` | Raising the audio thread out of ordinary scheduling, per platform. |
| `blocking` | A named `spawn_blocking`, plus the shutdown deadline. |
| `cli` | `livemixctl`: the desk from a terminal, over the same websocket the browser uses. |
| `e2e` | Browser-driven tests. |

**`crates/locales` stays, unused.** Settled by the user 2026-09-07. Nothing at
runtime depends on the generated crate and the tools still write it; that is
fine and it is not weight to drop. **Do not re-file removing it.**

## The model, and where each layer lives

The same entities are restated at five layers. Changing one usually means
changing all five, in this order:

1. `crates/livemix/migrations/0000-00-00-00-initial.sql` — the schema.
2. `crates/api/src/lib.rs` — wire types: requests, `StateEvent` variants.
3. `crates/livemix/src/config.rs` — the load-time model (`to_shared`).
4. `crates/livemix/src/shared/shared.rs` — the live authoritative state and every
   mutator. Fields the audio thread reads are mirrored into lock-free cells
   (`AtomicState`, `AtomicValue`, `AtomicMeter`, `AtomicSpectrum`).
5. `crates/livemix/src/db.rs` — statements, the `Op` enum, the drain.

Entities: **ports** (in/out, none/mono/stereo audio plus optional MIDI), **buses**, **bus input links** (a
send), **bus output links**, **direct outs** (`port_output_links`), **DCAs**,
**graph links**, **plugins** (`port_plugins` / `bus_plugins`), **plugin keys**,
**plugin taps**, **tracks**, **snippets**, **sessions**.

### A strip is a row and a keyed table

`ports`, `buses` and `dcas` carry no settings. A `ports` row is `(id,
direction)`; the others are an identifier alone. Everything a strip *is* — order,
width, name, colours, gain, mute, solo, trim, polarity, balance,
analyzer, tap point, monitor, `desktop` — is a keyed row in `port_config` /
`bus_config` / `dca_config`, listed in `api::ConfigField::{PORT_ROW, BUS_ROW,
DCA_ROW}`. Adding one of these is **not** a schema change: add the `ConfigField`,
put it in the `*_ROW`, read it in `config.rs`'s `set_config`, write it in
`db.rs`'s `port_value` / `bus_value` / `dca_value`.

`direction` is columned because it is the one value with no safe default.

Four rules follow:

- **A missing key is the default, and the default is the old column's `DEFAULT
  0`** — `Insertion::Unknown` / `Kind::Unknown`, *not* `::default()`.
- **Off is a written `0`, never a missing row.** Nothing removes a keyed row.
- **Persistence reads the struct, not `set_config`.** It falls through to
  `config()` only for what a client may set (name, channel, colours, `desktop`);
  gain, mute and solo must not be settable — they carry the exclusive-solo rule
  and the lock-free mirror.
- **`restate_mixer` writes `ConfigField::KNOB_ROW`**, not the whole strip.

Same shape elsewhere: a **track** row is its two targets (`id, kind, port_id,
bus_id, feed_*`) with the rest in `track_config` (`TRACK_ROW`); a **take** row
is `(id, track_id, recording_id)` with `at`, `offset`, `len`, `ord`, `mute` in
`snippet_config` (`SNIPPET_ROW`); a **plugin** row is `(id, host, kind)` with
`insertion`, `ord`, `enabled`, `output` in `*_plugin_config` (`PLUGIN_ROW`).
Targets, foreign keys and `kind` stay columned because a half-load would be
wrong rather than merely defaulted — a take on the wrong lane, not a take at
nothing — and because the indexes are on them.

**A link is the two things it joins**, and the rest is keyed beside it:
`bus_input_link_config` (`SEND_ROW` — a send carries a strip's worth, because a
send *is* a fader), `bus_output_link_config` (`BUS_OUTPUT_ROW`, the map alone)
and `port_output_link_config` (`DIRECT_OUT_ROW`, the map and a tap point). The
keyed table carries the pair and cascades from it. **A missing `channels` key is
`ChannelMap::AUTO`, not `NONE`** — zero is the never-written sentinel and means
*unset*, where `NONE` is a route somebody silenced.

**A graph link has no table**: it is `graph-link[0x1f]` in `port_config`
(`api::graph_link_key`/`graph_link_of`), holding a whole `api::GraphLinkConfig`
as one JSON object — which is what a keyed value being JSON buys, since the rule
is a tree and stays one. The port's own cascade takes its links with it, and
`Key::GraphLink` carries the port because a removal has to name the row after
the link is gone from shared state. `ClientEvent::GraphLink{Updated,Removed}`
carry it for the same reason. It is also the one keyed row anything *deletes*
(`Op::RemovePortConfig`): every other key is written rather than removed.
**A rule writes its empty list.** `Rule::always()` is `{"type":"all","rules":[]}`
and there is one spelling of it. It used to be `{"type":"all"}`, because the old
`graph_links.rules` column was serde's and serde left an empty list out, so
`All` and `Any` carried `#[musli(Text, default, skip_encoding_if = is_default)]`
to keep writing what serde had written. That is gone with the column.

**The hazard it left is worth keeping, because it is about musli rather than
about rules.** Those attributes were qualified `Text` for a reason: unqualified,
they took the field out of the *binary* encoding too, and a variant of a tagged
enum whose every field is skipped is one the descriptive decoder reads off the
end of. Every request carrying an empty rule was then refused by the server
without a word - and `AddGraphLink` sends `Rule::never()` and nothing else, so
**adding a rule did nothing at all**. Skipping a field on a variant that has no
other is the shape to be careful with.
`api::tests::a_rule_survives_the_wire` guards both directions.

**A recording goes furthest: its row is an identifier alone** and everything
about it — `file`, `rate`, `channels`, `format`, `frames`, `started` — is in
`recording_config` (`RECORDING_ROW`). It is the one row here holding no foreign
key and queried by nothing, so there is nothing a half-load could misplace; a
missing `file` is an unplayable recording, which the load already dropped with a
line in the log. `SampleFormat::to_stored`/`from_stored` is the one conversion,
as `Kind`'s is.

**Every keyed table is `<thing>_config`, singular, and its value column is
JSON** (`TEXT CHECK (json_valid(value))`) — a gain is `0.5`, a mute is `1`, a
name is `"main"`. A database livemix wrote is readable by anything that reads
JSON rather than only by something that knows which storage class each key was
written with. `cache` is the exception and stays `ANY`: it holds one
`musli::storage` blob per key and nothing in it was chosen by anybody.
`Kind::to_stored`/`from_stored`, `Insertion::to_stored`/`from_stored` and
`SampleFormat::to_stored`/`from_stored` are the one conversion each.

**A keyed value is `api::Value`** — an alias for `musli::value::Value<Global>`,
because the allocator is pinned everywhere one is held and spelling it in every
signature is one decision restated a couple of hundred times (`api::ValueExt`
for the readings, `api::value_from_json` for the way back). Three rules follow,
and two of them have already cost a debugging session:

- **An identifier is written as what it is called.** The `id!` macro's types
  encode by hand over any mode, testing `TypeId::of::<M>() == TypeId::of::<Text>()`
  the way musli tests its own: binary carries the `u64`, and anything textual —
  the stored JSON — carries the URL-safe base64 a log line, a filename and a
  surface's token all use. Transparent over the `u64` it was a bare number, which
  is not what an identifier is named by anywhere else.
- **A stored value is read by decoding it.** `ValueExt::decode::<T>()` is the one
  door — `as_i64`/`as_f64`/`as_bool`/`as_string` are it with the type filled in,
  and a structure (`GraphLinkConfig`, every versioned settings envelope) comes
  back the same way. So **a type says once how it is written down**, in its own
  `Decode<Text>` impl, rather than in a helper per reader: `Channel` and `Color`
  had one apiece and now have none. `api::value_of` is the way back, and is a
  free function because there is no value to call it on yet. The integer-stored
  enums are the exception and stay `to_stored`/`from_stored`: their wire form is
  the word and their stored form is the number with the `0` sentinel, so one
  `Decode` impl cannot be both.
- **The websocket speaks `Format::Descriptive`**, asked for by the client in
  `main.rs`, where it would otherwise speak `musli::wire`. Decoding a value asks
  the decoder what it is looking at, and only a self-describing format answers.
  This is safe to rely on because **neither peer may write anything until the
  format is settled**: `axum08::server(..).connect().await` is what produces the
  `ws::Server`, and it does not resolve until the negotiation reply has been
  flushed (musli-web 0.4.6). Before that, livemix's opening burst of state went
  out as `wire` and every config event in it was dropped — ports and buses
  arrived, names and colours did not. Every wire type carrying a value says
  `#[musli(global)]`, `StateEvent` included.
  - **`?format=json` swaps it, for reading the traffic by eye** (`crate::query`,
    a fact about how the page was *opened* and so stored nowhere). It is the one
    other self-describing format, and `query::format` refuses anything that is
    not — a `wire` asked for by hand would lose exactly what it lost before.
    JSON is the `Text` mode, so every `#[musli(Text, …)]` attribute in `api`
    comes into force at once and what crosses reads like the `*_config` tables.
    The toolbar says which format the connection *settled on*
    (`ws::Handle::format`, the server's answer rather than the request), and says
    it only when it is not the default — a diagnostic left switched on is
    otherwise invisible.
- **What survives is the reading, not the storage class.** JSON cannot tell
  `120` from `120.0`, so a real written whole reads back as an integer.
  `ValueExt::as_f64` widens an integer and `as_i64` truncates a real for exactly
  that reason; **never compare two `Value`s for equality** — musli-json picks
  its own number kind, so two values that are the same number are not the same
  `Value`. Where two payloads *are* compared — the raw settings page's drafts —
  what is compared is `ValueExt::to_json`, the one written form both ends agree
  on.
- **serde is gone from `api`, `livemix` and `web`** (`tools` keeps it for the
  SimpleLocalize files). `musli::json` is the JSON, and the raw window lays a
  payload out with `ValueExt::to_pretty_json` (musli 0.1.5's
  `json::to_string_pretty`) rather than by re-indenting the text: what a row
  shows and what it saves are then one encoder over one value, where a
  re-indenter of livemix's own could only approximate it. One casualty:
  musli's `PathBuf` impls are `cfg(any(unix, windows))`, so
  `wasm32-unknown-unknown` has none and `TracksConfig`'s directory is stored as
  text. Which is where it belonged anyway: JSON holds the name as it was typed.

**A session's two tables are one** (`session_config`): its name and colours
(`ConfigField::SESSION`) beside the JSON documents it is showing (`layout`,
`window[0x1f]`, `dock.left`), told apart by their key and by nothing else —
which is what a plugin's position already does beside its parameters.

### Independent channel endpoints

An input or output port's audio width is `Kind::None`, `Mono` or `Stereo`;
`midi_enabled` adds one event endpoint after the audio prefix. Both are keyed
settings, so MIDI can be switched without replacing the strip or its routes.
Audio processing must use the audio prefix, never the transport vector's length.
Event delivery locates the MIDI endpoint rather than assuming channel zero.

A graph rule stores a transport channel index. Changing audio width moves
the MIDI rule to the new suffix, including a dormant rule while MIDI is off;
audio rules on removed channels are removed so they cannot become MIDI rules.
These derived changes are sent unattributed so the browser that asked sees them.

The Virtual Instrument is an internal graph device. One queue is drained once
per cycle and replayed to every matched MIDI endpoint. It is not an input strip
and does not claim one particular channel. A peer likewise offers separate
audio and MIDI streams, with identity keyed by port and format.

Unrouted strikes are rejected against the authoritative rules before enqueueing,
even when no backend cycle runs. Last-route removal retires the queue under the
same model locks as admission. Its generation cancels a strike admitted before
disable or unrouting, even if that source is restored before the strike resumes.
A queue-ready notification only wakes the backend; republishing a graph port
there would let a delayed strike resurrect an already disabled device in the UI.

The main PipeWire mixer requests `node.always-process`: internal sources must
run without a hardware connection. The daemon supplies the clock; livemix does
not become a driver. Keep processing after the last route disappears too,
because note releases, synth tails and meter decay still need cycles. A predicate
based only on connected routes would suspend the engine before that work finishes.

The typing layout is settled: Z/X change octave. The user chose the familiar
keyboard layout over using those keys for extra notes; the remaining drawn
keys are playable with the mouse. Do not reopen that choice as a missing feature.

What reaches a channel is transient. Carries changes notify surfaces through
their own client events, not the configuration-update events: reusing the latter
made every graph flap rewrite the strip and its settings in the database.

**A release is owed until the next accumulator accepts it.** All 2048 keys and
16 sustain pedals exceed one event buffer, even before carried transport data
takes space. Route and playback note trackers retain rejected releases in fixed
bitmaps, and admit old offs before new strikes; a channel-wide panic would also
silence unrelated sources. A retired playback lane can still owe a bus synth
events after its last advertised MIDI source and audio tail disappear, so pending
releases keep that merge reachable and rearm the tail when a fresh batch arrives.
An unmerged bus must clear its events each cycle or stale offs rearm it forever.

Explicit MIDI panic is different from route cleanup: it deliberately stops all
channels. Each existing output retains its place in the 64-message burst until
admitted, and repeated presses coalesce while that burst is pending. Carried
messages precede the burst and newer admitted strikes follow it. A stalled
endpoint keeps its pending panic, including while its original PipeWire
transport retires. A fully removed or recreated endpoint does not, even if it
reuses the same strip or transport slot.

**Deleting a PipeWire MIDI output retires its original transport first.** New
producers and any audio endpoints disconnect immediately; the MIDI endpoint,
receiver identity and existing links remain while carried events and releases
drain. Its matching rules are removed, so no new receiver can inherit that debt.
Completion requires returned `NEED_DATA` IO slots, including both asynchronous
slots, not merely admission to a buffer. Receiver revisions catch replacements
that reuse a mix ID. A monotonic two-second deadline also wakes an idle backend;
replacement, expiry and shutdown warn rather than waiting indefinitely. Teardown
runs outside the processing callback. Network queue admission provides no such
remote acknowledgement, so this guarantee is specific to PipeWire.

Internal synths receive panic directly, including bypassed slots on idle buses.
Putting emergency stop in the ordinary MIDI merge would let a full buffer delay
it and would duplicate synthetic controllers in captures and external outputs.
The synth stops immediately, without waiting for its release envelope; other
effects keep their tails and transport keeps running. Clear the bus's old note
tracking before the next merge, so a new strike in that cycle still owns its
eventual release.

### DCAs

A DCA is a fader carrying no signal, only the strips assigned to it: its gain
multiplies theirs, its mute is theirs, soloing it solos each of them. No channel
layout, no meter, no analyzer, no chain — the audio thread sees it only as an
`AtomicState` folded into each strip's fader (`mixer::Dynamics::fold`). It is a
`DcaTarget` for ports and buses, and a `ControlTarget` like any fader. **This is
the only way faders are ganged**; control groups are gone.

A DCA's available controls derive from the union of its targets' published
`Carries`, through the same `dca_carries` helper for the strip and control
surface. Keep that as a presentation derivation rather than another backend
publication: a DCA has no signal to discover, and every input to this union is
already authoritative. A second stored answer would need an extra update path
for both route changes and assignments without adding information.

### Solo

**Solo keeps the normal processing graph running and
sums selected signals into a separate listening mix.** Normal external playback
is suppressed while solo is active. This replaces the old modes: configured
monitor outputs carry the solo mix, or ordinary outputs do when no monitor is
configured (user decision 2026-09-07). MIDI continues normally during solo,
including external hardware synth feeds; solo changes audio listening only.
Solo only routes and sums the selected source taps. The tap chooses whether
fader and effects are included; the receiving output's chain is not applied
again to that sum. Normal output signals, including monitor outputs, remain
available as solo sources without feeding the listening mix back into itself.
The user removed the “Solo ignores mute” override: hear the actual selected tap,
including the real fader/mute result after the fader. An alternate post-effects
unmuted signal would require changing or rerunning the processing chain.
Do not resume the parked path-gating drafts. Solo-safe was removed by
the user's decision on 2026-09-06: no strip exempts itself from this selection.
Its removal drops old MIDI mappings and saved control surfaces as whole setups
(versions 5 and 2), because their control definitions could name the removed
operation. The dated migration deletes those old rows and obsolete strip keys;
there is no compatibility spelling of the control.

Listening replaces only final device audio publication. Every normal output
chain and capture runs once before substitution; separate preallocated scratch
holds the listening sum so normal buffers and effect state remain intact.
Output meters still describe their normal selected tap, not device listening
level. A soloed output without a native receiver remains a processing demand.

An audio-capable, non-retiring output marked Monitor owns listening even when
disconnected. A MIDI-only monitor does not disable the audio fallback. This
decision follows configured audio width, not transient carries or peer presence,
so a graph flap cannot unexpectedly move listening to the speakers.

A soloed send uses its source tap and channel map at the bus's width. The solo
tap selects whether its send fader and balance are included. Disabled sends,
empty maps and the normal source-mute gate remain silent.

`SoloConfig` envelope version 2 drops the old mode, dim and mute-override setup
with a load warning. The retained source tap, exclusive selection and listening
level form one global setting; there is no compatibility path for retired modes.

**Exclusive** is enforced both server-side
(`SharedState::update_state`) and client-side (`Global::update_state`), because
the coalesced re-broadcast is attributed and dropped by whoever asked.

### A plugin's parameters

The picker restricts simple MIDI-preset bus chains to sound sources until the
chosen gap follows an enabled synth or generator that feeds the chain. The
bus-wide audio capability includes later plugins, so it cannot answer what an
earlier gap receives. Keys, taps, playback and unusual mappings retain every
choice: this conservative hint must not become a second signal-flow model.

`crates/dsp/src/descriptor.rs` is the one table: the server validates and decodes
against it, the audio thread addresses by the index constants beside it, the
browser builds its controls from it, and a surface addresses one by *key*
(`ControlAddress::Param`). A parameter that is not there does not exist.

**Adding one is two edits, and the second is not a compile error.** The `ParamDesc`
goes in the table (append the index constant, bump `PARAMS` — the constants move
with the table), *and the key goes in `api::ConfigField`*, which is the closed set
every stored key is parsed against. Without it `Plugin::from_state` panics on
`descriptor parameter key must be valid` the moment a plugin of that kind is
loaded — at runtime, on a real database, in `shared.rs`.

**A parameter is what the audio thread is handed, not a question it answers.**
Where two of them resolve to one number, the resolving is a function in the
parameter's own module and every end calls it (`expander::ratio_of`): the shaper
is configured with it, the browser plots the same curve with it, and the reading
under the control is that number through `format_value`. Two of those agreeing
and the third not is a picture of a processor that is not the one running.

**A switch beside a slider rather than the end of its travel.** An expander's
infinite ratio is where it stops being one and is a gate — an answer somebody
wants outright, not by aiming — and a travel that had to reach it would spend its
useful half (1:1 to 6:1) in its first inch. So `ratio` keeps 1..20 and `gate` is
a `.chip` in the ratio row's own cell (`plugins::Extra`), which takes the reading
over (`∞:1`) and puts the slider out of play still holding the ratio that comes
back. The same reading at the other end: a `range` at `-SILENCE_DB` is the depth
`from_db` gives exactly zero at, so it reads `∞ dB` — the gate shuts rather than
leaving a trickle, which `144.0 dB` does not say.

**A hold is a time and hysteresis is a level, so neither stands in for the
other.** `hold` keeps a detector open for a fixed span after the level drops;
a level parked *on* the threshold outlasts every span there is, and only a
second, lower threshold gets it back off. So `hysteresis` is how far under
`threshold` the level must fall before the detector lets go, resolved by
`expander::threshold_of` the way the ratio is by `ratio_of`: the shaper picks a
curve with it and the detector picks a threshold with it, and they are the same
number because they are the same call. At zero it is one threshold both ways,
which is the expander that had no such control. The shaper keeps `open` per
channel — the state that makes this a Schmitt trigger rather than a wider
threshold — and `Shaper::compute` keeps its stateless fast path for the case
where there is neither a hold to run down nor a second threshold to fall past.

**A key filter is on the detector, not on the signal.** `key_low_cut` and
`key_high_cut` are what the detector listens through, so a gate on a vocal is
opened by the vocal and not by the kick in the room with it; what comes out is
untouched. Both park at the ends of an `hz` control's travel (`MIN_HZ`,
`MAX_HZ`), where `KeyBand` designs no section at all and the detector costs what
it did before the control existed. It is filtered per channel *before* the
stereo fold, because the fold rectifies and a filter after it would be a filter
on the envelope rather than on the signal that made it.

### Two plugins shift pitch, and one of them shifts frequency

`plugins/shift.rs` is the delay-line shifter and the period search that locks its
window, and both the voice changer and the pitch shifter run on it. The shifter
used to be a *voice* — `voice::PITCH`, with a `cents` control the editor showed
and hid by which voice was picked, which is a second plugin wearing the first
one's face. It is `PluginKind::Pitch` now, and the voice changer has neither.

**An interval and a frequency shift are not the same operation.** `12-TET` and
`Hertz` multiply every partial by one ratio, which is the delay line; they are
one question asked two ways, an interval or a number of hertz against whatever
is playing, and `pitch::ratio_of` / `ratio_from_hz` are where the two spellings
become one number. `Frequency` *adds* the same hertz to every partial instead,
which takes them off the harmonic series and is a different construction — a
pair of all-pass chains standing a quarter cycle apart, mixed against a
quadrature oscillator. Three modes over one output, so the editor offers
whichever controls the mode reads, and crossing between the two *paths* dips
while moving between the two spellings does not (`pitch::is_harmonic`).

**The search takes the shortest period, not the best-correlating one.** Every
whole multiple of a period correlates about as well as the period itself, so
which one wins is decided by noise — and the window is indifferent, since a
multiple is still a whole number of periods. `Hertz` is not: locking an octave
low reads the note an octave low and asks for twice the ratio. So `OCTAVE_MARGIN`
takes the lowest lag scoring within a margin of the best, and the refinement
reaches three decimated steps rather than one, because at the slow end the coarse
search holds barely two periods and can sit that far short.

**The eight all-pass coefficients were found by search and are checked by
measurement**, not by reading them. Where the two chains are not a quarter cycle
apart the unwanted sideband survives, and a frequency shifter leaking its mirror
image is a ring modulator. `the_analytic_pair_is_equal_and_square` and
`the_two_chains_stand_ninety_degrees_apart` are what say the numbers are worth
anything; a set recalled from somewhere and pasted in measured 13 degrees out.

**A plugin that swaps between two signal paths reads which path per sample.**
Both of these dip the wet path to silence, adopt the other path and rise again,
and the adoption happens *inside* a block. A path latched once at the top of
`process` runs the old one for the rest of that block and the new one from the
next, which is a splice at the block boundary — exactly what the dip exists to
avoid, and it is worth about a quarter of full scale. What may be latched per
block is the expensive part, the period search; the window it produces is
answered whatever the path, because the other one may be taken up before the
block ends.

A mode requested during a dip remains the latest request. Finish the current
transition safely, then follow that request from the sample loop; waiting for
another control update loses the last selection. Period search must include a
requested or pending shifter, since either can start part-way through the block.
Tail declarations include a committed harmonic transition too, even if the
latest requested mode is non-harmonic again. Otherwise removing the source can
stop a bus before that still-pending delay-line path has finished.

### Keys and taps

- A **key** (`api::PluginKey`, one row per *input*) says which strip that input
  reads, where it is tapped, which channels fold. One source per input, so the
  grid's columns are one-hot down each input.
- A **tap** (`api::PluginTap`, one row per output *and* destination) says where a
  plugin output is delivered. Free toggles, like any routing matrix.

`api::KeySource` is the source half of a key on its own — a strip, the point on
it, the fold — which is what the mixer keeps one copy of however many inputs
read it (`mixer::Keys`, `Processor::refresh_keys`).

**A tap destination is an output port or a bus** (`api::TapTarget`): an effect on
an input channel feeds a bus the way that channel's own send does. It still has
no fader — what a tap delivers is the plugin's output at the map's gain, and the
bus's own strip is what it lands in front of. Which of a plugin's own ports the
chain runs through is `api::ChainPorts`, below. `shared::keyable` refuses a key
from the strip the plugin runs on; `shared::tappable` refuses a tap into the port
it runs on (a real feedback path).

**A bus is reachable from an input port's chain and nowhere else, and the cycle
is why.** The order is `read_inputs` → `mix_buses` → `merge_buses` →
`deliver_taps` → `write_outputs`. An input port's chain runs inside
`read_inputs`, so its taps are rendered before any bus takes its sources and can
reach one in the same cycle — which is why the bus half of the delivery is
`Taps::deliver_bus`, called from `Bus::mix` where that block is, rather than from
`deliver_taps` where the port half stays. A **bus's own chain** runs inside
`mix_buses` and an **output port's chain** inside `write_outputs`: both are at or
after the point a bus takes its sources, and `Taps::deliver` clears `filled` at
the end of every cycle, so such a tap would be *silent* rather than late. The
matrix voids those crossings (`routing-void-tap-bus`) and `tappable` refuses
them, rather than offering a route that quietly carries nothing.

**Two tables, not a nullable pair.** `port_plugin_taps` holds the port
destinations and `port_plugin_bus_taps` the bus ones, so every foreign key stays
real and the cascade goes on doing the work. There is deliberately no
`bus_plugin_bus_taps`.

`an_input_effect_feeds_a_bus_in_the_same_cycle` reads the bus's destination on
the *first* cycle the block is fed, because a tap landing a cycle late would pass
a test that settles first.

**Beware the name**: `api::PluginTap` of output `0` is also called a direct out
in places, and it is the opposite of the direct out below.

**An output nothing asks for is not rendered**, and its meter honestly reads
silence — so a UI drawing a plugin's output meters *asks*
(`api::SetPluginOutViewRequest` / `RemovePluginOutViewRequest`, the analyzer
views' transient shape: keyed `(client, view)`, purged on disconnect, replayed
to a fresh backend by `initialize`). `Processor::refresh_taps` folds watched
plugins' outputs into the rendered set beside what the chains and taps already
need, so the rendering costs exactly as long as a bar is on a screen. The main
output is in that set: what the chain carries away is a *sum* now, so the block
the plugin worked in place is no longer the main output's own reading. The
frontend's one door is `components::PluginOutsWatch`.

**A port is a port, so both sides carry a meter** — `api::SampleTarget::PluginIn`
beside `PluginOut`, a bank per side in `AtomicPluginMeters`, and the editor draws
each through the same `Channel` every other port on the desk is drawn through.
**The two sides are gated differently, and the reason is which readings already
exist.** An output that is rendered at all is rendered *because something asked*,
so reading it is a scan over a block that is in hand either way — routed or
watched, exactly as `an_effects_outputs_read_what_they_are_producing` and
`a_watched_output_reads_without_being_routed` pin it. Nothing but the editor ever
wants an *input's* reading, so that scan is taken only while a view is open on
the plugin (`Chain::set_metered`, off the same `plugin_out_views` demand). Gating
the outputs on the view as well looks tidier and is wrong: it silences the meter
of an output that is being delivered somewhere, which is what the first of those
two tests caught.

**Which of a plugin's own ports the chain runs through is a mask per side**
(`api::ChainPorts`, `ConfigField::ChainIn` / `ChainOut` in `PLUGIN_ROW`,
`api::SetPluginChainPortRequest`; one switch per port, togglable in the routing
window (`routing-in-chain`, on every line an effect puts on either axis) and on
the plugin's own editor (`plugin-port-chain`, a row per port), saying the same
words in both places).

- **An input joined to the chain is fed by it.** The main audio input is the
  block the slot works; the detector input joined to the chain reads that same
  block, which is what *its own input* has always meant.
- **An output joined to the chain carries it on, and several joined outputs
  sum** into it (`Blocks::add_from`). `Chain::chain_outputs` asks for every
  joined output past the main one to be rendered, because only the main output
  is the block the plugin worked and the rest are read back out of a scratch.
- **No output joined is an effect in a *send***: it runs, its detector reads,
  its taps deliver and its analyzer draws — and the strip goes on carrying what
  it was carrying, because the block the plugin worked was never the strip's.

`ChainPorts::DEFAULT` is every input joined and the main output alone;
`ChainPorts::trim` cuts a stored mask back to what the plugin actually
declares, so a mask kept against one kind cannot join a port of another.

**A port taken off the chain is wired from the routing window instead.** Every
input a plugin declares can be keyed off a strip (`api::PluginKey` — an input
index and a `KeySource`; `port_plugin_keys` / `bus_plugin_keys`,
`api::SetPluginKeyRequest`), and every output stands on the source axis with its
taps.

**A press on a port opens the matrix aimed at it** (`RoutingFilter::effect_port`):
the strip the plugin runs on pinned to the axis that port stands on — an output
is a source, so the rows; an input is a destination, so the columns — with the
plugin's ports opened out there and the other axis left whole, because that is
where the thing to wire it to has to be. `Routing::showing_effects` reads the
pinning: a window narrowed to one effect with neither axis pinned shows its
ports on both, which is what the line menu's *only this effect* opens.

The *source* of a key is made and broken on the matrix; the *tap point* on that
source is a property of the key rather than a crossing, so it is chosen on the
input's own row in the effect's window (`plugin-key-tap`), and only once there
is a key to carry it. **Keying an input takes it off the chain in the same move**, and clearing
the key puts it back: the chain wins wherever it is joined, so a key that
changed nothing would be one decision asking for two presses. An input that is
neither joined nor keyed reads silence (`Aux::silent`, `Blocks::silence`).

### A plugin's own width, and the chain as a route

**A plugin is not the strip's width unless it says so.** `api::PluginWidth` is
either `FOLLOW` — as wide as the strip it stands in, which is what a plugin
dropped on a mono channel and on a stereo one should each do without being told
— or a count it keeps wherever it is moved
(`ConfigField::PluginWidth`, `api::SetPluginWidthRequest`, `fx-width` in the
editor's routing section).

**So the chain is a route like any other, and carries a `ChannelMap`.** One per
port per side, in `ChainPorts` beside the joined mask; unset is the natural fold
between the two widths, which is the whole of what the chain used to be. Both
sides' maps are stored packed into one row each — `ConfigField::ChainInChannels`
/ `ChainOutChannels`, one port per sixteen bits, `ChainPorts::channel_bits` —
because a map per port is five rows on every plugin otherwise.

**The plugin works a scratch of its own width**, not the strip's block, and
`Chain::process` maps the strip into it and each joined output back out. The one
exception is the `straight` case — same width, fed by the chain, main output
alone, both maps unset — which is almost every plugin on almost every desk and
is worth the branch: it is one block rather than two and a copy each way. The
scratch is a field of the `Slot`, provisioned on the control plane, because the
audio thread cannot allocate one.

**The chain stands on the routing matrix as an end of its own**: `End::Chain`,
`Cell::Chain`, `api::RouteAddress::Chain`, drawn as an *In chain* line at the
strip's width and opened out per channel like anything else. One line per host
per axis rather than one per effect — it is the same chain every effect in the
strip is standing in — and it is a source on one axis and a destination on the
other, because a plugin input is fed by it and a plugin output feeds it.
`Crossing::of` gives it the ports of the effects in *that* host and voids
everything else: it is the strip's own signal where the effect sits, not
somewhere to send anything.

**Whether the chain runs through a port and which channels it crosses on are one
fact.** A crossing pressed to nothing takes the port off the chain and one
pressed back on puts it there (`set_plugin_chain_crossing`), the same move a tap
makes when its map empties — so the switch on the port's row and the crossings on
the matrix cannot disagree.

**The editor wires a port the way the matrix does, because it is the same
press.** `plugins::chain_map` draws a little grid of the matrix's own
`LinkToggle` under the port's row — channels down the side and across the top,
`plus` for an offered crossing and the link glyph for a made one — rather than
inventing a second vocabulary for the same decision. It is drawn only where
there *is* a decision: a plugin as wide as the strip and wired the natural way
has one crossing per channel and no choice in them, so the port keeps to its one
row and `keys.rs` can still read that row as the port's name.

**A plugin can be called something** (`ConfigField::Name`,
`api::SetPluginNameRequest`, `plugin-name` in the editor). `Plugin::tag` is the
name or the kind's short tag and is what a chain slot on the mixer strip wears;
`Plugin::title` is the name or the kind's whole label and is what a window title
and a confirmation say. Two compressors on one strip were the same three letters
twice.

### Buses, direct outs, sessions

Mixer-view visibility stores only hidden exceptions: every strip starts visible,
and showing one again removes its exception. The former positive `shown` set
served only a test-only hidden default. Mixer-view envelope version 4 drops
version 3 per-session view settings with a warning; it does not drop the desk's
channels, routing, recordings or strip settings.

A bus is a *mix*: sources summed at the bus's width, one master strip (pre-chain
→ fader+balance → post-chain), then handed to each destination. Both sides carry
a `ChannelMap`.

**A direct out is that delivery with the bus taken out** (`port_output_links`,
`shared::Port::outputs`, `api::PortOutputUpdatedEvent`,
`SetPortOutputChannelsRequest`). Row per pairing, both ends cascading, empty map
= unwired; no enabled flag, no removal request. It has **no fader** — the source
strip's own rides it (`InputPort::source_ramp`, so mute arrives with it;
`deliver_direct` does not know solo exists). It *does* have a tap
point (`api::SetPortOutputInsertionRequest`); **resolve it with
`Insertion::direct_out`**, never by hand — it is the one place `Unknown` means
`PostFaderEffects`. A row made by choosing a point writes `ChannelMap::NONE`. The
row is held on the source; removing an output clears the matching slot from every
input (`rebuild_direct`). Both sides key on port slot.

A **session** owns no audio state: it is a saved view (windows, visible strips)
plus a name and colours, all of it in `session_config`. `SessionId::DEFAULT` is
zero, always exists, cannot be removed.

**A client reads and writes the settings of the session it joined, and of no
other** — which is what makes a mixer or a surface *belong* to one. The single
exception is `api::SendToSessionRequest`, and it is deliberately not `SetConfig`
with a session on it: what may cross is one `api::SessionItem` (a `mix[0x…]` or a
`surface[0x…]` — the two rows that hold one arrangement and outlive the window
drawing it) under an identifier **the server settles**. Every session that has
drawn its shipped mixer has written `mix[0x1]`, so the commonest send of all is
one whose name is taken at the far end; `SharedState::send_to_session` keeps the
identifier where it is free and draws another where it is not, rather than
writing over what is there. It answers where the item landed, and *that answer is
the whole of it*: a move is this copy followed by the sender unmaking its own,
so a
session removed between the press and the write must not take the arrangement
with it.

### What a database with nothing in it comes up with

`Db::load` seeds only when `ports`, `buses` *and* `dcas` are all empty, and what
it writes is `Config::default_desk`: four **stereo** channels `Ch 1`–`Ch 4` (a
desktop source is two channels — a browser, a player, a game — so a mono channel
would fold what arrives, and narrowing one afterwards is a press where widening
it is a thing you first have to know about), each in
its own `CHANNEL_STYLES` colour, every one of them a **send into the `main` bus**
(not a direct out — a direct out has no fader and no place in the mix), and that
bus delivered to a stereo `main` **output port**. `Config::new` is the same thing
with nothing arranged on it: the session and the bus alone.

**A mixer with nothing in it cannot be learned from** — a send, a bus and an
output are each something you would otherwise have to know the name of before you
could make one.

`Db::persist_initial` is the **only place a configuration is written whole**, so
anything added to either constructor has to be stated there too; it is why that
function writes bus links and direct outs at all. `Db::without_default_desk`
takes the desk back off, which is the browser suite's (see **Browser tests**).

## Recording tracks

A **track** is bound to a strip (`api::TrackTarget`) and a point on it; that pair
answers both directions — it captures what arrives there and plays back summed in
at the same point. A **feed** (`api::TrackFeed`) *replaces* the tap as
destination; unset means the tap, resolved in the one place, `Track::feeds()`, on
both sides of the wire. The two rings are built to two widths
(`tracks::Formats`). A take whose width or rate disagrees is **refused**
(`api::Fold`, default `Fold::Refuse`); `Fold::Natural` folds on the disk side
(`file::fold_block`). No resampler.

**A lane says which kinds it takes off its tap** - `api::TrackCapture`, stored
as `ConfigField::Capture` in `TRACK_ROW`: both, audio, or notes. The choice can
only ever **narrow** what the point actually offers, and `TrackTarget::offers`
is the one place that is decided, so the desk and a browser reach the same
answer: a port offers its configured audio width and optional MIDI endpoint;
a bus offers both. **An unwritten key and a
discriminant from another build both read as `Both`**, which on a port is what
every lane did before the setting existed.

**Do not derive the offer from `BusData::carries`.** `refresh_feeds` computes
`carries.audio` partly from `Captures::records_audio`, so a lane reading it
would keep itself alive - it would record audio because the bus carries audio
because the lane records audio. A bus offers both by construction instead.

**Recording both is two takes, not one take of two files.** A take is one
recording, and the two kinds are two files, two lengths and two rows - so
`store::Lane` holds `writing_audio` and `writing_notes` and `start_take` is
called once per kind. The two playback halves keep their own `Cursor`, because
they top up separate rings and run out at different places, and **the generation
and arrangement reset is taken once, above both**, or one half swallows the
other's restart. On the audio thread `Playback::sums` is the sample half and
`Playback::sends` the note half: one readiness for the two would let the samples
answer for the messages.

**What the tap offers is decided per signal, not per lane.** The picker draws
all three answers and greys the ones the point cannot give, and **what is lit is
what would be recorded now rather than what is stored** - a lane left at both on
an audio channel reads audio, because saying "both" there would be the setting
reading itself back rather than an answer.

**Three ways a take comes into being, and only two of them are a history
step.** Recording one and `tracks::import` place a take without remembering
anything; `DrawTake` remembers `Undo::DropSnippet`, because a stretch dragged
out on a lane is a gesture like every other edit to a take and has to come off
with one press. The empty editor uses the same request with its first note:
creating a take and writing that note must be one undo step, not two requests
with a shell left behind if the second fails. All three go through
`place_recording`, and in all three **the file goes down before any row names
it**: a recording naming a `.lmid` that is not there reads as an empty take and
refuses every edit, where a file nothing names is collected by the reaping
pass.

**Editing is non-destructive**: a move writes `at`, a cut leaves two rows over
one file at different `offset`s, and a file is *set aside* once nothing names it
(`tracks::store::reap`). Audio is `f32` WAV under `$XDG_DATA_HOME/livemix/tracks`
(or the `tracks` config row), named `<timestamp>-<SnippetId>.wav`.

**Nothing in livemix unlinks a take.** `tracks::retired` is the only thing the
reaping pass may do with audio: move it to `<tracks>/removed/` and write a
`.removed.json` note beside it carrying `api::RetiredPass`. Only the Settings
page (`SettingsTab::RetiredTakes`, `api::RemoveRetiredTake`/`RemoveRetiredTakes`)
deletes for real, on a press.

**A retired take says what set it aside, not why.** `RetiredReason` was an enum
of one variant drawn as a column that always read the same sentence, which is
`RetiredPass` written a second time in a weaker form; the *why* does not vary
and is said once, in the hint above the list. Give it back a field only when
there is a second answer the pass cannot express - a take replaced by a
re-record, say - and not to satisfy a doc comment that promised a list.

**A set-aside take is named by the `removed/` list and by nothing else** - not
by a reference count, not by the undo step that could restore it - so its
lifetime is not a history depth. Every path that sets one aside puts it in the
list, undo eviction included, and the two ways out are back onto a lane or off
the disk on the person's say-so. The leak this closed is the general lesson:
*who still names this recording?* was asked in three places and answered three
different ways, and the worst of them was silent, because `History::recordings`
read a snippet's **first part** and so the audio under a crossfade looked
unreferenced. **One question wants one answer**; where the same question is
asked twice, expect the two answers to have drifted.
Undo eviction and history protection share `Undo::recordings`, including whole
deleted lanes and every part of a deleted take. Deduplicate recordings before
retiring them: several snippets can name one file. MIDI files are retired with
the same metadata as audio, but do not own an audio peak file with the same stem.

Takes were vanishing with nothing to read afterwards; **a new way to lose one
must add a `RetiredPass`, never a `Storage::remove`.**
- **The note is a file, not a row, and it has to be.** A wrong or empty
  database orphans every recording at once and the startup pass then collects
  them all — so a record kept in the database would be destroyed by the very
  event it exists to explain. `RetiredPass::Startup` versus `AfterRecording` is
  what tells that case from an ordinary tidy-up.
- A listing is one directory deep (`Storage::list`), so `removed/` is out of the
  pass's sight without the pass knowing the module exists.

**Undo is the server's** (`shared::Undo`, `api::UndoRequest`), one global
history, stored in the `cache` table's `history` row. It has to be server-side:
the reaper collects recordings nothing names, and the history is what names them
— on **both** sides of the cursor. It is one list and a cursor, not two stacks.
**So the undo depth is the real lifetime of a deleted take**: past `UNDO_DEPTH`
(64) the step naming it falls off the end and the audio is orphaned. That, and a
history blob that will not decode (`Snippet` is musli-encoded, so its shape
changing between builds discards the lot), are the two ways ordinary use loses
audio — both now leave a retired take with a note rather than nothing.

**A lane's fader, mute and solo are the lane's own** (`SetTrackStateRequest`,
all three together at knob rate; keyed `ConfigField::{Gain, Armed, Mute, Solo}`
in `TRACK_ROW`, so no schema change). They were the *tapped strip's* until
2026-08-19, on the argument that a second mute over one signal is two answers to
one question. It is a different question: a strip's mute silences the channel,
live signal and all, where a lane's is about which of the takes you are hearing.
**A lane's solo never reaches the desk's** — `api::SoloConfig` is asked across
strips and selects audio for listening; soloing a lane is muting the other
lanes and stops there, resolved once per cycle in `Playbacks::poll` (mute wins
over solo, and both are the fader's *target*, never a branch).

**A take carries a mute too, and it is not a fader** (`snippets.muted`,
`SetSnippetMuteRequest`): a muted take is not read from the disk at all, filtered
beside `recording` in `tracks::store::play` — the same question, whether this
take is part of what the lane plays. Which is why `arrangement_of` hashes it, and
why it is not an undoable step: the way back from a switch is to press it again.

Arming is the lane's own `armed` and nothing else; the strip's record button is a
**derived proxy** for the lanes tapping it (`SetStripRecordRequest`,
`sync_strip_record`) with no state of its own. A lane may have **no tap**
(`Track::target` is an `Option`) — removing a strip detaches its lanes rather
than deleting takes; `refresh_tracks` drops a track with no target.

The **transport** has no row: `playing`, `recording`, position, seek generation.
Position rides the 60fps meter frame; rolling goes on the 1s poll.
`Transport::seek` moves position and generation **together** — a browser drops
frames carrying the old generation.

Disk MIDI playback reserves room for a whole frame's records when they fit an
empty ring. A larger frame cannot ever satisfy that reservation, so it resumes
from its admitted prefix across disk passes instead. Seek and arrangement
changes discard that partial cursor with the old read-ahead. This guarantees
disk-ring progress without duplicates; it does not make an oversized frame
sample-accurate or remove the realtime accumulator's own limits.

**Every edit to a take goes out as that take's own event**
(`ClientEvent::Snippet{Updated,Removed}`), and there is no other way to say one.
Three things hang off it and none of them hangs off the lane's:
`restate_arrangement` recomputes what the lane plays, the drain keys it
`Key::Snippet` so the row is written, and `SnippetUpdatedEvent` is the only wire
form carrying `at`, `offset`, `len` and `ord`. `TrackUpdatedEvent` carries no
takes at all, so a restack announced as `TrackUpdated` — which is what
`reorder_snippet` did until 2026-08-26 — reached no other browser, stored
nothing, and left the disk side playing the stack it had already read ahead, for
ever rather than for the read-ahead: `lane.played` still matched a hash nothing
had recomputed. **A lane the take has *left* has to be restated by name**
(`restate_lane`), since the funnel resolves a take's lane by looking it up and
can only answer the one it is in now; `move_snippet` is where that is done.

**A take is one contiguous stretch of the transport**, so a seek ends it exactly
as disarming does (`Recording::generation` against the transport's, in
`tracks::store::capture`) and the pass after opens another at the new playhead.
Its length is measured from `at` and the gap to the playhead is filled with
silence, so seeking an hour forward under a rolling tape would otherwise write an
hour of silence into the file in one blocking pass — and seeking backwards would
lay everything after it down where the audio before it left off.

**A muted lane is filled like any other.** A lane's mute is its fader's target
(`mixer::playback`), so the audio thread goes on *draining* its ring: a disk side
that stopped filling would run it dry and then hand back audio from before the
mute the moment it was let go. A *take's* mute is the other question and is
answered by not reading the file at all.

`db::Key` places `Track` then `Snippet` after `Port`/`Bus`; that is the schema's
order and a `Snippet` above `Track` fails the foreign key.

### The realtime rule

At every tap point, in signal order:

```
tap(analysis, at)    the meter and the spectrum
capture(at)          what arrived here
inject(at)           what a track plays into here
```

**The head of an input strip happens before its first tap.** Trim, polarity and
balance are the first thing a channel meets — trim is what a preamp knob is — so
the meter, the pre-fader chain, every route *and the take recorded at
`PreFader`* all read the corrected signal, and a take played in there is not put
through them a second time. That pair is what makes recording a take and playing
it back the identity it is at every other point. What it gives up is the knob
still acting on a take already on the disk, which is the ordinary consequence of
recording after a stage.

**Capture reads before injection**, so a track can never record itself. Buses and
output ports are easy hosts; an **input port** is not — the point between fader
and post-fader chain is never written, so a capture there applies the fader as a
*ramp* and an injection forces `post` to be materialized. `InputPort::post_at`
names which of the two post-fader points the scratch stands for, and
`post_serves` is the single comparison the block and ramp readers make
(`source_block`, `source_ramp`), including when solo reads the actual tap.

**A route hears a take played in at or before its own tap, and not after** —
the same rule a post-fader *chain* follows. This is the shape of the one report
that has looked like a routing fault: a take played into a strip at
`PostFaderEffects` while a send off that strip reads `PostFader` leaves the bus
silent, *and* moves the strip's own meter, which taps `PostFaderEffects` by
default. Two correct behaviours that together read as "the bus is not receiving
data even though it is linked".

**Two sends the user never configured can differ**, because `Insertion`'s
default for a new send moved from `PostFader` to `PostFaderEffects` in `e5f96ee`
(2026-07-26) and `bus_input_links.insertion` is a stored column: rows written
either side of that hold different points. There is no migration and there
should not be — a stored `PostFader` cannot be told apart from a deliberate
pre-fader send. The fix is per-send, on the route's own `source-tap`. See
`mixer::tests::a_take_past_a_sends_tap_moves_the_meter_and_not_the_bus`.

### Where the code lives

- `crates/livemix/src/tracks/` — `ring.rs` (SPSC ring, the only `unsafe` here),
  `file.rs` (WAV, peak sidecar), `store.rs`, `export.rs`, `import.rs`,
  `peaks.rs` (**the only place a waveform is read from disk**, plus a
  byte-bounded LRU shared across sockets), and `Exchange`.
- `crates/livemix/src/mixer/capture.rs` and `playback.rs` — the audio-thread
  halves.
- `crates/web/src/components/tracks.rs` — the window.

**The audio thread never opens a file, never allocates, never waits.** Buffers
are provisioned on the control plane; `refresh_tracks` reuses them. **A full ring
drops the block and says so** — `Producer::write` / `Consumer::read` answer
`false`, folded into the cycle's health window as `track_overruns` /
`track_underruns`. **Nothing on the disk side may hold a shared lock across file
IO** (`Store::play` copies out from under the lock first). All disk work goes
through `blocking::spawn`.

### Where a take actually goes

`crates/livemix/src/storage.rs`. **Four operations and no more** — `open`,
`create`, `list`, `remove` — with `read`/`write` provided on top of them, so
everything above the byte level (WAV, the peak pyramid, the reaper's rules) runs
the same whichever backend is under it. An abstraction that offered `read_wav`
would be one where two backends could disagree about what a WAV is.

- `storage::Disk` is the filesystem; `storage::Memory` is a map of
  `Arc<Mutex<Vec<u8>>>`, and a reader **shares the buffer** with the writer, so a
  take played while it is being recorded behaves as it does on a real file.
  Chosen with `Application::with_storage`; the browser suite and `tracks`' own
  unit tests use memory, and nothing there doubts that a filesystem works.
- A `Handle` is `Read + Write + Seek + Send + Sync` because that is what `hound`
  asks of a WAV — the reader seeks to a frame, the writer goes back to patch the
  header — and because `Store` holds a writer across its blocking hops.
- **The directory and the storage travel together** as `tracks::Files`
  (`SharedState::track_files`): a path is built from the one and handed to the
  other, and asking for them separately is two chances to hold one and forget
  the other. `Files::is_unset` (an unresolved directory) is the one thing that
  stops a mixer recording.

**`Store::work` is not cancel-safe; only `Store::tick` may go in the `select!`.**
`Store::offload` carries the lanes out and back, so a future dropped between
loses the WAV writer and the ring ends for the life of the process
(`Exchange::claim_disk` hands each out once). Await the work in the arm's *body*.

### Waveforms

A take's waveform is *asked for* (`SnippetPeaks`), not broadcast, and it is a
**pyramid** (`api::PEAK_BUCKET`, `PEAK_LEVELS`, `api::peak_level`,
`tracks::file::Peaks`). Each level is half as fine as the one below; merges are
exact (min of mins, max of maxes). **`api::peak_level` lives in `api` because
both ends must reach the same answer** before either speaks. The request carries
`from`, `to` and `bucket` — `from` makes watching a take grow cost a tail rather
than being quadratic, `to` stops a long take being sent whole. `Ask` in
`components/tracks.rs` is every reason a waveform is refetched; an unchanged ask
is not repeated. A take not on screen is not drawn (`percent_of` is unclamped and
the timeline clips).

**A summary and the take it is of drift apart in one direction, and three places
guard it.** A reply describes the stretch that was asked for, and the take can be
cut or pulled in under one already on the wire. So: only a take that *grew at its
far end* is a continuation (`tracks::continues` — the head of a cut matches on
every other count, and read as one it asked for a tail it already held, decided
there was nothing to fetch, and never asked again); a reply is appended only
where the audio it names actually ends (`Peaks::absorb` compares `origin` as well
as the bucket index, because a re-cut take renumbers its buckets and an answer
about elsewhere can land on the index that is free); and the drawing shows only
the buckets the take plays (`waveform::drawn_buckets`). The last is not belt and
braces: `per_column` is asked how many buckets there *are*, so extra ones are not
merely clipped by the box — they decide the resolution the whole shape is drawn
at, which is why cutting a take changed nothing on screen.

While a take is being written its **finest level only** lives in shared state,
published as appends (the in-progress bucket is never published, so nothing is
replaced); coarse levels are folded on demand over complete groups
(`Peaks::fold_from` rounds down where `build_levels` rounds up). Once it stops it
is a sidecar file, written once; a missing or undecodable sidecar is rebuilt by
reading the WAV.

**An answer that carries no samples says whether it is one.**
`SnippetPeaksResponse::answered` is false where the desk had nothing to read
from - no tracks directory yet, no such take, a summary it could not open -
because all of those otherwise come back as a bucket, an origin and no samples,
which is exactly what a take that is genuinely silent over the stretch answers
with. A lane absorbed the first as the second, drew flat, and never asked again.
`Tracks::resolved` reads the field; the retry cap behind it is only a backstop
for a take nothing can ever be read for.

`api::SampleFormat` / `recordings.format` **describes** a file and is read-only —
nothing sets it. `Float32` is `0` and the safe answer. Import is `POST
/tracks/import` (`tracks::import`): bytes stored as they arrived, refused before
anything is written, and **the file goes down before any row names it** (the
`RecordingId` is drawn in the route). `file::read_frames` divides integer samples
by `SampleFormat::scale`, the magnitude of the *negative* rail.

## Event flow

`SharedState` mutators push `ClientEvent`s (`shared/client.rs`); the audio
backend, each websocket and persistence all drain the same queue.

**Every walk of the client set goes through `Inner::live_clients`, which gives
the lock back before the handles it upgraded are dropped.** The slab holds
`Weak`s and `client::Inner::drop` calls `remove_client`, which takes that same
lock — so a walk that upgraded in place and let the handle go inside the lock was
one drop away from a non-reentrant `parking_lot::Mutex` deadlocking on itself,
holding `clients` forever. Every other thread that touched shared state then
wedged behind it: **the whole control plane, and the web server with it, because
`serve` is an arm of `Application::run`'s `select!` rather than a task of its
own.** The audio thread reads lock-free mirrors, so the desk went on playing —
which is what the report looks like from outside. It needs a race to happen at
all (`upgrade` succeeds only while somebody else holds a strong reference), and
the thing that supplied one was `livemixctl`: a browser holds its client for as
long as the tab is open, where the tool connects, reads the burst and closes.
`shared::tests::a_client_may_be_dropped_by_whoever_is_walking_it` is the guard.

**Adding a field to a persisted entity means touching:** `api`, `config.rs`,
`shared.rs`, `db.rs` (for ports/buses/DCAs just the `ConfigField` — see above;
anywhere else the base schema **and** a dated migration, a statement, an `Op`, an
arm in `Pending::drain` and in `present_ops`, and `load_all`);
`crates/livemix/src/web.rs` (**both** the per-event broadcast and the
`take_state_dirty()` bulk re-sync); `audio/`'s `update_from_client`;
`crates/web/src/state.rs` and the arm in `crates/web/src/main.rs`; and the
component.

**Knob-rate changes** (gain/mute/solo/trim/balance) queue no event: they write
the lock-free mirror and set a coalescing dirty flag
(`mark_observers_state_dirty`). The audio thread polls and never needs waking.

**Persistence drains at once and writes on a clock.** `Db::drain` records only an
identity (`Key` + `Tense`); `Db::flush` resolves it against shared state and
writes one transaction at most once a second (`FLUSH_INTERVAL`). It is a rate
limit, not a debounce. The **broadcast path is not on this clock**. `Pending` is
a `BTreeMap<Key, Tense>` whose variant order is the schema's, so parents precede
children and removals come last — **reordering `Key` is a correctness change**.

**The dirty flag carries an origin**: `take_state_dirty` answers the `ChannelId`
that asked, and the re-sync is reported through the same `Reporting`, so the
browser that moved the fader drops it. Without that, a drag fights the pointer.
Two contributing channels collapse to `ChannelId::NONE`.

**And that is why an answer the asker could not predict has to come back
unattributed.** A browser drops any event stamped with its own channel, because
it has already drawn what it asked for - so where one request makes the desk
decide something *else*, reporting that as the asker's own doing sends it to
every browser except the one that pressed the button. The virtual instrument is
where this was found, 2026-09-06: pressing the switch published a graph node and
a port, attributed to the presser, so the browser that asked got no keys, nothing
in the device picker, and a switch that did not move - while every other browser
saw it correctly. Six of seven browser keyboard tests failed on it, and only
because the guard drives its request through a channel; every other test here
asks as nobody, which is exactly why nothing had caught it.

`SharedState::as_desk` is the way to say it: the same state reporting as the desk
rather than as whoever asked. **Reach for it whenever a request makes the desk
mint, publish or retire something the caller did not name** - a browser presses a
switch and expects a switch to move, and does not draw a node into its own
patchbay to meet the answer.
`a_browser_that_asks_for_the_device_is_told_about_it` is the guard.

## Audio backend

**PipeWire's own source is checked out at `~/repo/pipewire` and is the source
of truth — read it rather than inferring from headers and behaviour.** The user
points to it deliberately. It has settled in minutes questions that had taken
an afternoon to reason about: whether a client can ask for legacy MIDI over
UMP (it cannot — `spa/plugins/alsa/alsa-seq.c` decides from ALSA's own
capability, consulting no peer), and where the canonical UMP conversion lives
(`spa/include/spa/control/ump-utils.h`, `spa_ump_to_midi`). Useful entry
points besides those: `pipewire-jack/src/pipewire-jack.c` and
`src/pipewire/impl-*.c`. Note the checkout may be a version ahead of the
installed daemon — check `pw-cli info 0` when a difference could matter.

`crates/livemix/src/audio/`. One cycle is strictly linear:
`read_inputs` → `acquire_outputs` → `mix_buses` → `deliver_direct` →
`deliver_taps` → `write_outputs`.

- **No allocation in `process`.** Buffers are provisioned to `MAX_BLOCK_FRAMES`
  on the control plane; cycle-local metadata uses a `bumpalo` arena.
- **A plugin tap is rendered where the plugin is and delivered in one phase**
  (`mixer::Taps`, `plugins::Outs`) — between the bus mix and the output pass is
  the only window, since an output accumulator is zeroed in `acquire_outputs` and
  read in `write_outputs`. Input and bus chains are delivered the same cycle; an
  **output port's** chains run after, so those are delivered one block late,
  deterministically. An output nothing rendered delivers *nothing* (the
  per-scratch `filled` flag), so a stale buffer cannot loop. Output `0` is copied
  out by `Chain::process`.
- **Routing is keyed on port slots** (`Slots`, one dense run per direction),
  which survive a port changing channel layout *and* moving between nodes.
- **A rule outlives the channel it names.** Narrowing a port does *not* delete
  the rules on the channel it loses — the rules window says as much
  (`rules-channel-absent`), and a rule is written against a graph that moves. A
  rule's own end is resolved per channel (`Bridge::strip_endpoint`), so one
  naming a channel that is not there resolves to nothing and
  `reconcile_graph_links` takes its links down, exactly as for an unplugged
  device; the channel coming back puts them up again. **Which means a
  `PortUpdated` has to dirty the reconciler** — a port's width is not a graph
  event and touches no desired link, so nothing else would ask.
- **A cascade is reported unattributed** (`notify_created`), like a creation and
  for the same reason: the client asked for the *port*, and which links go with
  it is livemix's own answer. Attributed, the browser that asked is the one place
  the removal never reaches — it keeps a link the server no longer has, offers it
  for editing, and every edit lands on a mutator that finds nothing and reports
  nothing.
- **A link livemix made is livemix's to keep.** `pw-link -d`, a patchbay, and
  the server tearing one down because an endpoint blinked are one event
  (`StreamEvent::GraphLinkRemoved`), and none of them says the *rule* — or the
  device switch — has changed. `Bridge::note_graph_link_removed` forgets the
  handle and marks the reconciler dirty; the next pass finds the slot empty and
  asks again. It has to look in **two** places: a rule's links live in
  `graph.created`/`by_object`, a device's internal wiring in `Device::links`.
- **A link the daemon *refused* is a link that never was**, and nothing else says
  so: a removal reaches the bridge through the registry losing a global, and a
  link that never bound has none to lose. The slot stayed occupied, every later
  pass saw a link it believed it had made, and the rule stayed unapplied for the
  life of the process — restarts included, since the belief is rebuilt the same
  way each time. `Core::Error` names the proxy it is about, so the stream turns
  one naming a link into `StreamEvent::GraphLinkFailed` and
  `Bridge::note_graph_link_failed` gives the slot up. It deliberately does **not**
  dirty the reconciler, or a permanently refused link would be asked for and
  refused as fast as the loop turns; what asks again is the world moving, or
  `api::ReapplyGraphLinkRequest` — the button beside each rule, and the same
  tear-down without the removal. Deleting the rule and writing it out again was
  the only gesture that cleared `created`.
- **A link somebody else made is a third answer, and livemix adopts it rather
  than ignoring it.** Three words, and they are three things: a **graph link**
  is a *rule*; a link livemix made for one is its own, held by handle
  (`GraphLinkObjectId`) and known by global through `Stream::is_own_graph_link`;
  a **foreign link** (`api::ForeignLink`) is a real PipeWire link onto a livemix
  port that livemix did not ask for — a patchbay, `pw-link`, a desktop putting a
  device back.
  - **The registry now watches every link global**, not only the ones this
    client created (`consts::INTERFACE_LINK` in `Stream::registry_global`,
    `client::GraphConnection`, `StreamEvent::GraphConnection{Added,Removed}`).
    It had none: `INTERFACE_LINK` was a constant nothing matched on, so what the
    graph was actually *wired* like was the one thing livemix could not see, and
    a port carrying audio read as unwired.
  - **The livemix end is resolved through `Bridge::strip_endpoint` read
    backwards** (`strip_endpoints`), never by walking the mappings a second way:
    a rule's own end and the end a foreign link is found on are then the same
    answer by construction, device nodes included — which matters, because an
    external peer links to the *device* node, not to the port feeding it.
    `publish_foreign_links` skips livemix's own links and anything whose far end
    is not a port the patchbay draws a row for.
  - **A rule takes over the pairing it names.** `reconcile_graph_links` destroys
    any foreign link joining the pair a rule is about to link — on *every* pass,
    not only where it is making one, since a rule already in force is exactly the
    case where somebody wires the same pair again afterwards. Two links carrying
    one signal into one port is that signal at twice the level.
  - **Adopting is the same press that makes a link**, and the browser sends only
    `AddGraphLink`: the removal is the reconciler's, because a client asking for
    it would be undoing somebody's wiring on the strength of a rule the server
    has not accepted yet.
  - `Stream::destroy_graph_connection` is `Registry::Destroy` by *global* id
    (`Client::registry_destroy`) — `Core::Destroy` names a client-side proxy,
    which a link livemix never created has none of. Nothing is forgotten on the
    way out: what says the link is gone is the registry saying so, and a refusal
    (no permission over that global) arrives as nothing at all.
- **Not there and not yet are different answers** (`Endpoint::Absent` /
  `Pending`, from `Bridge::strip_endpoint`). A channel a rule names that the port
  no longer has is settled and its links come down; an id the registry has not
  handed over is no answer at all and the links stand. Read as one `None`, a rule
  reconciled a moment too early took its own links down and — the pass having
  just cleared `dirty` — never put them back. Anything pending re-dirties.
- **A silence that dropped nothing is not an xrun**, on either side. The way out
  has always said so (`Acquire::Unnegotiated` → `output_inactive`); the way in
  now does too (`Delivery::Inactive` → `input_inactive`). A mix is listed from
  the moment `port_set_io` maps its IO area — before `use_buffers` has given it
  buffers, before the peer has run a cycle, and an async area decouples the two
  ends by one more (`PortMixInner::slot`) — so **every source that starts playing
  is silent for a few cycles by construction**. `PortMixInner::delivered` latches
  the first block that changes hands and is what tells *starting up* from
  *stalled*; it lives on the IO area so a re-link starts over. `is_negotiated`
  is checked first because `next_input` on a mix with no buffers is an *error*,
  and on this path an error ends the audio thread for the life of the process.
  An empty chunk is `input_inactive` too, and that rule lives in `read_inputs`
  rather than in one transport — what a block of no samples means is the mixer's
  answer whoever delivered it. `input_size_mismatch` is `!= duration`, both
  directions: an adaptive resampler alternates either side of the quantum, and
  counting only the shortfall made one condition read as two.
  - **`input_inactive` is the one counter `HealthEvent::total` leaves out**, so
    it colours neither the tray nor the status badge nor its own row in the DSP
    panel (`dsp::Counter::fault`). Renaming the transient without that would
    only have moved it. `output_inactive` *is* counted, and the asymmetry is
    real: a silent output leaves its peers re-reading the block they have, which
    is audible; a silent input leaves silence, which is what the source gave.
- **An empty sequence is not a small publish, and publishing one wedged the
  output pool.** A MIDI port's ordinary state is that nobody has pressed
  anything, and `write_outputs` used to publish a zero-control
  `SPA_TYPE_Sequence` anyway, once per cycle, forever. PipeWire's **control**
  mixer — which is what an `application/control` input port gets, where audio
  gets the audiomixer (`setup_mixer` in `impl-port.c`) — skips a sequence it
  cannot read a control out of, and skips it *before* writing `NEED_DATA`
  (`spa/plugins/control/mixer.c`). So an empty publish is a buffer the peer
  never acknowledges and livemix's `recycle` never gets back. The only other
  release is the one `have_data` performs on the buffer it *displaces*, and that
  lands after the next cycle has already tried to acquire — so with the two
  buffers such a link negotiates, both slots stayed parked and every later cycle
  counted an `output_xruns`. Nothing was ever dropped: there was nothing to
  drop. Two rules came out of it, and either alone is sufficient:
  - **A channel with no events releases its buffer instead of publishing**
    (`Transport::release`). It is the output side of the rule the input side
    already had — a quiet link costs the emptiness check and nothing else.
  - **`ParamBuffers::BUFFERS` advertises a default of 3, not 1.** The default is
    what decides the count, exactly as the comment beside `SIZE` in
    `add_port_params` already worked out: PipeWire fixates a range to its default
    and takes `SPA_MIN` of that, so a default of 1 leaves the number entirely to
    the peer. Two is the number the pool deadlocks at, because two async slots
    can park two buffers; the third is the slack that makes the displaced-buffer
    release enough on its own.
  - The counter half is `has_peers`, which the `Acquire::Busy` arm was the only
    one in that match not gated on — the device path (`cross_channel`) had gated
    the identical condition on `listening` the whole time.
- **Every gain ramps across the block** (`math::add_ramp`, `math::scale_ramp`).
  Mute is the fader's *target*, not a branch.
- **Inside a plugin the same rule has two halves.** Continuous parameters live in
  a `Config` that `reconfigure` sets as a target and `process` glides
  (`plugins::Smoothed`, `plugins::Glide`); structural ones (delay read offsets)
  go to `Delay::retarget`, which crossfades over 30 ms. `Glide::glide` is an
  exhaustive destructure with no `..` so a new parameter must be classified
  before it compiles.
- `Insertion` picks where a meter taps and where a route reads its source
  (`Analysis::taps(at)`, four points). A **plugin's** analyzer is
  `SampleTarget::Plugin { host, id }` instead, one `SpectrumTap` per chain slot;
  both ends resolve its `Insertion` through `SampleTarget::tap` (`Unknown`).
- The graph **clock is the daemon's**: the `client` crate mirrors the `settings`
  metadata `clock.*` keys (`Stream::graph_settings`), and
  `Stream::force_graph_quantum` writes `clock.force-quantum`. Enforcement is
  driven by `StreamEvent::GraphSettingsChanged`, not a timer.

### Ports that are their own nodes

A port can stand in the graph as a node of its own (`api::ConfigField::Device`).
A **media class is carried by a node**, so a channel the desktop can pick has to
be one: a livemix *input* publishes `Audio/Sink`, an *output* `Audio/Source`
(`Bridge::open_device`, `device_props`: `audio.channels`, `audio.position`,
`node.virtual`, `livemix.port`).

- `node.name` is `livemix.<port name>` folded to alphanumerics and hyphens (an
  identifier); `node.description` is the strip's own name (the row a device
  list draws). Punctuation-only names fall back to the identifier.
- `device.icon-name` is set **only when `install::installed_icon` says the file
  is there** — an unresolvable icon name draws the broken-image placeholder.
- **A device node hangs off the livemix node; it does not replace a port on it.**
  The strip's port stays where it always was, and the device node gains an
  *auxiliary* port per channel facing it (`Device::aux`), joined to the strip's
  own port by an ordinary link (`Bridge::reconcile_device_links`). A sink's
  auxiliaries are outputs and a source's are inputs — the opposite side from the
  one the desktop reaches (`Device::aux_direction`). `process_device` carries
  each channel across, and that is the whole of what a device does in a cycle.
- **The link is what makes the scheduling PipeWire's problem.** A node's
  activation is only signalled once everything it depends on has finished
  (`trigger_target_v1` in `private.h`), and a link is how a dependency is stated,
  so the mixer and the device run in the order the audio travels and the block
  crosses through buffers the graph owns. Nothing here decides which node runs
  first, and nothing counts what happens when they disagree.
- **`node.async` is the mixer's alone, and no node carries `node.group`.** Async
  sets `PW_NODE_ACTIVATION_FLAG_ASYNC`, which leaves a node out of the `pending`
  count the driver waits on: an exemption from the cycle's deadline, earned by a
  node running a whole desk of plugins and paid for by no guarantee of running
  exactly once per cycle. A device does one memcpy per channel, so it is **held
  to the cycle** — it is counted, and the graph waits for it.
  - **That difference decides who signals whom.** The daemon leaves an async node
    out of every peer's `required` (`activate_target`), so an async node must not
    signal its peers either — `ClientNode::end_process` reads the flag out of the
    activation record and stays quiet for the mixer, signals for a device.
    Triggering anyway decrements a counter nobody raised: it can wake a peer
    before its real dependencies finished, and the decrement that *should* have
    woken it then lands on -1 and is lost.
  `node.group` only ever meant "same driver" (`keys.h`), which a link now says
  properly and without pulling **whatever a device was linked to** onto livemix's
  driver with it. Ports advertise `SPA_IO_AsyncBuffers` on both sides
  (`add_port_params`), since a link is async only when both of its ports do — so
  the internal link is async and the crossing costs a fixed cycle.
- **One index.** The *transport index* (`PortIndex`) is the livemix node's local
  port id, for every port, device or not (`PortMapping::index`). The *slot*
  (`PortMapping::slot`) is what routing `Vec`s are keyed on and must stay dense.
  `Bridge::transport_index` answers `None` for a device node's own ports: they
  are no part of the mix.
- Toggling the switch is an **ordinary incremental edit** now — it adds or
  removes a node beside the port rather than rebuilding the port.
  `Stream::destroy_node` queues **descriptors**, not fd numbers, for removal from
  the poll set, gives back every region the node had mapped (activation, peers,
  IO areas, port buffers), and clears its pending process bit — the slab index is
  handed straight back out. A device's links are destroyed by name before its node
  is, so no handle is left pointing at nothing.
- **A mapping is unmapped when its last user goes, and not before**
  (`client::memory`). `Memory::insert` `mmap`s a memfd once and counts it;
  `map` hands out `Region`s that are *non-owning views* of it, counted in the
  same `users`. Only `File`'s `Drop` unmaps. So a `Region` is `Clone` and freed
  by hand — never give it a `Drop`, that double-unmaps — and `free_file`
  refuses to go below zero, leaking one file rather than tearing a mapping out
  from under the audio thread. Nothing unmapped at all until this landed: every
  `AddMem` leaked its whole mapping, and since restarting the audio thread does
  not give a *process* its address space back, the leak eventually failed
  `mmap`, killed the thread, and exhausted the supervisor's eight restarts into
  "running with no audio".
- **A port id is free only once its destruction has been sent**
  (`Ports::remove` / `Ports::recycle`). `remove` queues the id for the flush;
  the flush in `Stream::run` sends `client_node_port_destroy`, calls
  `free_with`, and only *then* recycles it. Recycling at `remove` meant a
  remove-and-add inside one reconcile pass handed the same id straight back
  out, so the flush that followed destroyed the port the caller had just been
  given and freed its regions under it.
- **A block that goes away between the guard and the take is a missed block,
  not a fault** (`PipeWireDeliveries::next`). `is_negotiated` and `have_data`
  read `status` out of the peer's IO area and `next_input` reads it again, so a
  peer moving in between leaves `NoData`; `InvalidBufferId` is a buffer id
  written against the buffer set `use_buffers` has just replaced. Both are
  ordinary during renegotiation, so they answer `Missed`/`Inactive` like the
  guards above rather than latching `error` — which ended the audio thread, the
  whole desk, over one mix losing one cycle. Same rule as `process_device` and
  as an `Op` naming a destroyed node.
- **One reconcile pass sweeps the mixer once, not once per host.**
  `refresh_keys` and `refresh_taps` each walk every input, output and bus
  and allocate as they go, and both answer from the *finished* state — so
  `Reconcile::finish` runs them after its attach loop rather than
  `attach_plugins` running them per host. The `plugins` lock is dropped first:
  it is held on the audio thread, so it is held for the rebuild and nothing
  more.
- **An external link belongs on the device node, not on the port feeding it**
  (`Bridge::strip_endpoint`, which is what `reconcile_graph_links` resolves a
  rule's own end through). While a strip stands as a device its port on the
  livemix node is internal wiring; wiring a peer there too would be the same
  audio arriving twice on the way in, and on the way out a peer taking the mix
  straight from the mixer while the device carried the same block again.
- **A cycle that was not ours is not ours to end.** `start_process` is a
  `TRIGGERED -> AWAKE` compare-and-swap and `end_process` an `AWAKE -> FINISHED`
  one; a wakeup that finds neither returns having touched *nothing*, which is
  word for word `process_node` in `impl-node.c`. Forcing `FINISHED` on the way
  out — which this used to do — writes over the `TRIGGERED` the driver has
  already put there for the *next* cycle, so `trigger_target_v1`'s
  `NOT_TRIGGERED -> TRIGGERED` fails, no eventfd is written, and a node the graph
  is waiting on (a device is) never completes the cycle. There is nothing to put
  back: `node_ready` resets the status of every active node at the head of each
  cycle. A device whose `Device` has gone still *claims* its cycle and ends it
  empty, so the peers waiting on it are signalled.
- **A wakeup that outlived its node is spent, not an error** (`process_device`).
  Refusing it ended the audio thread — the whole desk, over one channel switched
  off. Same rule as an `Op` naming a destroyed node.
- **Every input buffer is given back, whether or not there was anywhere to put
  it** (`cross_channel`). A peer's buffer only comes round again through
  `need_data`, so walking away from a full input because the output was busy
  starves the *producer* a cycle or two later — and for a device that producer is
  livemix's own mixer.
- **A device's cycle is counted like the mixer's.** `process_device` folds its
  faults into `Processor::window` through the mixer's own counters — no free
  buffer is an `output_xruns`, a peer with nothing ready is an `input_xruns`, and
  so on — so the DSP panel, the status badge and the tray cover a device node
  too. A fault is also logged at `debug` naming the port, since the window itself
  is the whole desk's and cannot say which node starved.
- `publish_graph` excludes livemix's own nodes, devices included.
- A keyed config value the graph reads is translated into a port update at the
  head of `update_from_client`'s drain — `Device`, `Name` and `Channel` only.

**Advertising `EnumPortConfig` is a promise, and the answer it wants is new
ports.** WirePlumber configures every `Audio/Sink`/`Audio/Source`
(`item.node.type = device`, which no property opts out of): it reads
`EnumFormat`, suspends the node, writes `PortConfig` — and then *waits*, and what
it waits for is the node's **ports changing**, not a param being restated
(`si_audio_adapter_set_ports_format`: "the task finishes with new ports being
emitted"). Its skip-without-waiting path compares against WirePlumber's own
cached mode and format, which are empty on a fresh item, so a first configure
always waits. A node whose ports never move never finishes it — and the stalled
transition takes **the whole routing pass** with it, so *nothing on the machine*
can start or resume playback, livemix or not.

So `Bridge::apply_device_config` answers `SetParam(PortConfig)` by tearing down
and rebuilding the device's **desktop-facing** ports (the auxiliaries are
livemix's own wiring; no manager has an opinion about them). Two rules in it:
- **Build the replacements before removing the originals.** `Ports::remove`
  queues an id for destruction *and* hands it back to `Ports::insert`, so
  removing first gives the replacement the id that is about to be destroyed and
  the destroy wins — leaving a sink with no input ports, reported as "Failed to
  create links because of wrong ports".
- **Only `PortConfig`, never `Format`.** `Format` arrives just before it;
  answering both rebuilt twice per configure and the second pass pulled the ports
  out from under the adapter that had just resolved them.

**What makes a device node a device**: `EnumFormat`, `EnumPortConfig`,
`PortConfig` and `Props`. `pipewire-pulse` refuses a node whose sample spec, map
or volume it cannot read; WirePlumber must read `EnumPortConfig` and write
`PortConfig`. livemix reports `dsp` as the only mode. `write_audio_format` is the
one writer: `EnumFormat` says `F32` (what the node carries), the format inside
`PortConfig` says `F32P` (what the ports negotiate). An unnameable channel map is
refused whole. The livemix node itself publishes none of this — it is an
`Audio/Duplex` with no single format.

**When the graph stalls, ask the activation records.**
`RUST_LOG=livemix::schedule=debug` makes every node say once a second where it
stands — status, `pending`/`required`, `driver_id` against `active_driver_id`,
the signal/awake/finish times — and the same for every peer it is expected to
wake, plus the `Stats` counters since the last report. Switching it on is also
what **bounds the audio thread's `poll`**: a stalled graph sends no wakeups, so a
diagnostic waiting for one would stall with it. The node whose `pending` never
reaches zero is holding the cycle; one whose two driver ids disagree is one
`node_ready` is walking straight past.

**A device node is where the desktop's volume control lands.** It publishes
`SPA_PARAM_Props` (`Bridge::publish_device_props`), read and written, so KDE's
applet, `wpctl` and `pavucontrol` drive the fader. What crosses is a **gain**,
not a slider position (`SPA_PROP_channelVolumes` is defined as linear).
`apply_device_props` puts an incoming volume through `SharedState::update_state`
and then **restates the node** with what the fader took. A restated param must
say it moved: `Parameters::set` toggles `SPA_PARAM_INFO_SERIAL`;
`Parameters::accept` (the server's own `SetParam`) deliberately does not.
Following the fader is a poll (`Bridge::sync_device_props`), not an event.

### A MIDI device is not a node

**What the graph offers is a port**, and only sometimes a node. PipeWire's ALSA
sequencer bridge publishes **one** node called `Midi-Bridge` and hangs every MIDI
device on the machine off it as port pairs — a keyboard, the MIDI socket on an
interface, the kernel's own through-port — told apart by `port.group` (one value
per sequencer client) and named by `port.alias`, which is `<client>:<port>`. So
a list of MIDI devices built by *node* offers one row called `Midi-Bridge`,
standing for all of them at once, and no device on the machine can be named.

`web::components::midi_devices::offers` is where that is answered: a node is a
device unless its MIDI ports carry more than one `port.group`, and then each
group is one. The rule it writes names the node and enumerates the group's
aliases (`node.name = "Midi-Bridge" and (port.alias = … or …)`) — **the group is
grouped by and never named by**, since a sequencer client number is drawn again
on the next plug. Both directions of an endpoint carry one alias, which is what
lets a single rule reach both directions of a controller: one written on the input
finds its controls, and the same one written on the output finds its feedbacks.

**Verified on a running daemon 2026-09-07.** `Midi-Bridge` carried exactly one
port pair per sequencer client — `client_14` for the kernel's through-port and
`client_24` for an interface's MIDI socket — with `port.group` holding that
client number, one `port.alias` shared by both directions, and `object.path` of
`alsa:seq:default:client_NN:{playback,capture}_0`, which spells the transient
number again and so is no better an identity. No node on the machine carried
`node.group` or `driver.group` apart from the daemon's own dummy and freewheel
drivers.

**But `Midi-Bridge` is not the only `Midi/Bridge` node.** The same daemon also
published `bluez_midi.server`, whose single group `group.0` makes it one device
under the rule above, correctly. Its aliases are the bare strings `in` and `out`,
which is why a rule must keep naming its node: an alias is unique within a
bridge and nowhere else.

Nothing on the server needs to know: `audio::control::matching_ports` has always
matched a rule against a port's properties over its node's
(`api::GraphPort::matched`), so a rule naming a port resolves exactly as one
naming a node does.

Related: **what reaches the browser's graph model at all** is `is_signal`, not
`is_audio` — audio *and* MIDI, not video or control (`client::GraphPort`). Read
as "is it audio", every keyboard was filtered out of the one window that exists
to find them in, so a MIDI channel could be made and never wired.

### What a backend can be asked for, and what the page calls it

`api::BackendCapabilities`, answered per `AudioBackendKind` and **about the stack
rather than the machine** — whether PipeWire shares its quantum is true before
livemix starts, where whether the settings object is bound moves under a running
mixer (`GraphClockEvent::writable`).

`QuantumControl` is the block size's half, and it is an enum rather than a flag
because one bool could not say what WASAPI is: `Negotiated` (one size the machine
shares, which is what `enforce` and Apply are remedies for — `is_shared`),
`PerStream` (livemix's own devices, so no remedy but still a size to pick —
`is_settable`), `Fixed` (nothing to ask). It decides three things at once: which
controls are live (`settings::remedies`, a free function so the PipeWire answer is
asserted somewhere — the browser suite runs with no audio thread and will never
see a backend report itself), which of two vocabularies the readings are named in
(`Settings::word`, appending `-device`; `l10n::tests::both_clock_vocabularies_are_complete`
holds the pair together, since appending is invisible to the literal key scan),
and what the page itself is called (`SettingsTab::label`, the one page named after
what is running). **A control a backend cannot honour is disabled and explained
beside itself**, never hidden and never explained under a different control.

The audio backend is its own settings page, ahead of the clock in the rail: it is
the choice that reframes everything on that page, and it used to be a row at the
foot of it filed under the name of one of its own answers.

**The block size and the rate are both settings, and both are nearly closed
sets** — a handful of answers and a field for one that is not among them
(`components::Number`, as `Select`'s `custom`; `GraphConfig::CHOICES` and
`::RATES`). Powers of two and the two rate families are what everything else
thinks in, and neither is what a machine is limited to: a WASAPI endpoint counts
in multiples of a `fundamental` that is often 480, and a graph takes any number
inside its window. **`Select` names its answer by looking it up**, so a typed one
has to be put on the list or the button goes blank — `select::include_current`,
which every nearly-closed caller uses.

**Both bounds are livemix's, never the machine's.** `GraphConfig` clamps to what
livemix can be *asked* (`MIN_QUANTUM`/`MAX_QUANTUM`, `MIN_RATE`/`MAX_RATE`); what
a machine will actually run is **warned about and never corrected**
(`Settings::out_of_range`, `::rounded`, `::rate_refused`), for the reason a
backend that will not start keeps its stored name — a setting made on one desk
has to survive being read on another.

**Apply carries the size and the rate together** (`ForceQuantumRequest`, one
`ClientEvent::ForceQuantum`): each metadata write re-drives every driver in the
graph, so sending them apart is two re-drives for one press with a moment in
between where half of what was asked for is in force. `enforce` covers both. On
WASAPI the rate is `MATCH_FORMAT` — it moves the shared-mode *engine*, so there
is no resampler at all — and is refused outright while another application holds
the engine, which is an ordinary answer and reported as one.

### What a WASAPI stream asks for

`audio/platform/windows/stream.rs`. **Shared mode is not a latency floor, it is a
default nobody chose.** The engine's own period is 10 ms and a stream that says
nothing gets it whatever the hardware can do, so livemix says: `Attempt::all`
lays out every preference in the order it is worth having and the first one the
endpoint takes is the stream. Each attempt opens a client of its own — a client
whose `Initialize` failed is one to let go of, and `SetClientProperties` is only
accepted on a fresh one.

Four preferences, and an endpoint may refuse any of them without there being
anything wrong with it:

- **Raw** (`AUDCLNT_STREAMOPTIONS_RAW`) takes the vendor's own signal processing
  out from in front of the mixer. Asked only where the endpoint's
  `RawProcessingSupported` property said yes (`Endpoint::raw`, read once at
  enumeration).
- **`MATCH_FORMAT`** runs the *engine* at livemix's rate instead of resampling
  into it, and is answered with `AUDCLNT_E_ENGINE_FORMAT_LOCKED` when somebody
  else has the engine. `AUTOCONVERTPCM` is the fallback and always was.
- **A quantum**, and `None` from the config is **nobody having said** rather than
  "take the engine's" — answered by `Ask::Low` with the smallest period the
  endpoint takes that is at least `LOW_LATENCY_MS`. Not the endpoint's *minimum*:
  asking for a small buffer moves every application on that endpoint down to it
  until livemix exits.
- **`AudioCategory_Other`**, which is the default signal-processing mode and so
  where the small periods are. A category is not a label — every mode carries its
  own packet-size constraints.

**Options are set before the periods are asked for**, not merely before the
stream is opened: what an endpoint will take is answered per mode, so asking
first would measure the wrong one. A locked engine
(`AUDCLNT_E_ENGINE_PERIODICITY_LOCKED`) is reported as what it is — another
application's answer, with the period it is actually running at from
`GetCurrentSharedModeEnginePeriod` — because otherwise it reads in the log as a
device refusing a period it takes perfectly well.

**A desk runs one cycle and its endpoints have periods of their own.** The cycle
is a *setting*; every endpoint resolves its own period against its own `Periods
{ default, fundamental, min, max }`, and nothing makes any of them agree. So a
FIFO is filled in lumps of one and drained in lumps of the other, and its fill
sawtooths by the larger of the two. **Every rule in `audio::pacing` is therefore
measured in `max(cycle, packet)`, never in the cycle alone** (compiled on every
platform because they are rules about numbers and a platform this workspace
cannot build on is one whose rules nothing checks). Three of them, and the third
is not like the other two:

- `target` — the fill a drifting capture FIFO is held at, and so what it costs in
  latency. A cycle runs only once every input holds a whole block, so one block
  is the *edge* a desk stalls at and what is being picked is the slack above it:
  half a packet, the middle of the swing. A capture path costs one block plus
  that, so a cheaper one is a shorter block on both sides, never a thinner
  cushion.
- `bound` — where the oldest frames are dropped, `FIFO_LIMIT` of the longer
  period. Sized against the cycle alone, a FIFO is bounded below the height of
  its own sawtooth: an ordinary late wake overflows it, the excess is dropped,
  and the drop is counted as `drift_dropped` — which the DSP panel calls **Clock
  ahead**, so the desk reports drift against clocks keeping perfect time.
- `lead` — how far ahead of a render endpoint the mixer may work, and the one
  place two periods disagreeing is a **ceiling rather than a cushion**: it is
  back-pressure (`transport::has_room`, asked by both `ready_for` and
  `Transport::acquire`), so measured in the cycle it caps how fast the desk can
  run at all. A deck of 32 in front of a device asking for 512 could work 64
  frames ahead, so every wake of that device was answered with an eighth of the
  block it asked for and the capture FIFOs behind the throttled cycle overflowed
  — reported as *Clock ahead* on a desk whose clocks were fine and whose only
  fault was a deck set smaller than its playback device. `RENDER_LEAD` cycles or
  one whole packet plus a block, whichever is larger.

**The clock endpoint is not exempt from any of this**, and was until `074a75b`
made the block size a setting rather than that device's answer. Anything reading
`Output::packet` as "the cycle, here" is reading a coupling that is gone.

**`Auto` picks one number once.** `Ask::Low` is resolved *per endpoint*, so under
`Auto` an interface answering 144 frames sits beside a microphone that will not
go below 480 — the ordinary shape of a laptop with something plugged in. `bind`
resolves the clock endpoint first and asks every other endpoint for *that*; each
still fits it to what it can do, but they aim at one place rather than each at
its own floor. Note that `Auto` on this backend is **not** "leave the device
alone": it is `LOW_LATENCY_MS`, and the settings page says so
(`clock-auto-hint-device`).

## The audio thread, realtime, shutdown

**The backend owns a thread, not a task** — `Application::run` spawns it with
`thread::Builder::new().name(AUDIO_THREAD)` and hears back over two `oneshot`s.
A blocking task is a borrowed thread, which is not something to hand a scheduling
policy to.

**A daemon going away is not livemix going away.** A PipeWire restart ends the
connection the backend is built on and the thread comes back with an error; the
desk is still here, so another thread is started (`start_audio`, `AudioRestart`)
on a doubling backoff — 250ms to 8s, eight attempts, and then livemix stops
because a machine with no PipeWire is not somewhere a mixer waits forever. A
backend that lasted `SETTLED` counts as having *worked*, so the next failure
starts its own count: measured rather than reported, because a backend that ran
for an hour and then lost its daemon and one that fell over eight times in a row
look identical from the control plane. A new thread is a new tid, so
`realtime_applied` is cleared and `sync_realtime` runs again; and
`SharedState::clear_graph` empties the patchbay, because what livemix can *see*
of the graph went with the connection that could see it — and the pass that
publishes it diffs against a snapshot the new backend has not got.

**Resolving the setting is the control plane's; doing it may not be.** The thread
reports a `realtime::Thread` (its tid); `sync_realtime` in `application.rs`
resolves `GraphConfig::realtime` against the launch default — only it knows how
the process was started, which is what an unset value defers to — and publishes
the answer as `realtime_wanted`. On Linux it then promotes and demotes that tid.
The `realtime` crate is a `platform.rs` picking one backend: Linux tries
`sched_setscheduler(SCHED_FIFO)` first and rtkit second (rtkit is not always
there, and asking it first costs a bus timeout). `RLIMIT_RTTIME` is bounded
before either. **Being refused is an outcome, not an error** — `realtime::promote`
answers `Granted`/`Denied`. `--no-realtime` is the launch default;
`GraphConfig::realtime` is an `Option<bool>` overruling it, reported as
`realtime_wanted` / `realtime` / `realtime_supported`.

**Where `realtime::SELF_MANAGED`, `sync_realtime` publishes the question and
stops.** On Windows the answer for an audio thread is MMCSS (`realtime::ProAudio`,
the `Pro Audio` task at `AVRT_PRIORITY_CRITICAL`), which registers whoever *calls*
it and reverts on whoever holds the handle — so neither half can be done to a
thread from elsewhere, and `SetThreadPriority` on a thread MMCSS is managing
overrides the band it assigned, holding the whole registration for less than it
is worth. So `windows::Scheduling` reads `realtime_wanted` on the one-second tick,
joins or reverts on its own thread, and answers `clock.realtime` itself. It is a
*poll* because a doorbell would be one more thing to ring from every place the
setting can move. `Granted::ProAudio` / `api::Realtime::ProAudio` are their own
readings: the other grants say the kernel put a thread at the front of a queue,
this says the scheduler undertook to serve it.

Shutdown is three bounded steps, because dropping a runtime waits forever on
blocking tasks: (1) `Application::run` signals the audio eventfd and waits
`AUDIO_SHUTDOWN_TIMEOUT`, then carries on — the DB flush matters more; (2) `run`
returns so `block_on` hands the thread back; (3) `main` calls
`blocking::shutdown(runtime, SHUTDOWN_TIMEOUT)`. **Every `spawn_blocking` goes
through `blocking::spawn(name, …)`** — a raw one is invisible and hangs the exit
silently. `open-browser` is the usual suspect.

## How a control address is spelled

`api::ControlAddress` has one text form, and it is the one thing that survives
into stored mappings, stored surface cells, `data-control` in the DOM, and a
person's clipboard. **Every word of it is spelled out**, since 2026-08-31:

| what | spelled |
|---|---|
| an input / output port | `in:` / `out:` |
| a bus, a DCA, a send | `bus:` / `dca:` / `send:{bus}:{port}` |
| a track, the desk itself, a crossing | `track:` / `global/` / `route/` |
| an effect's parameter / switch | `fx:{host}:{plugin}/` / `fxs:{host}:{plugin}/` |
| a chain host, inside those | `port:` / `bus:` |
| the target after the `/` | `gain`, `mute`, `solo`, `trim`, `balance`, `polarity:{channel}`, `analyze`, `tap`, `monitor`, `record` |

It was abbreviated (`pi:`, `po:`, `b:`, `d:`, `s:`, `t:`, `g/`, `r/`, `pol:`,
`bal`, `safe`) and the change was a **hard break**, chosen with the cost stated:
nothing reads the old spellings, so a mapping or surface written by an older
build no longer resolves. `control::tests::an_address_is_spelled_in_words` holds
the vocabulary and also asserts the old forms *fail*, so the break stays a break.

**Two things spell a strip, and they must agree.** `ControlStrip`'s `Display`
is one; `mix_view::StripKey::to_token` is the other, and its own doc says the
spelling is shared deliberately -- "a second spelling of a port id in a stored
payload is a second thing to keep in step with the tables". Nothing checked
that, and they silently disagreed the moment `api` was renamed, putting two
spellings of one port into one stored payload.
`mix_view::tests::a_strip_token_is_spelled_as_an_address_spells_it` now derives
the expected word from `ControlAddress` rather than hardcoding it.

**An identifier prints as base64, not decimal.** `in:AAAAAAAAAAc/gain` is port
7. `FromStr` accepts decimal too, which is why hand-written test fixtures work,
but anything *matching* on a printed address has to expect base64 — a
completing field that filtered on the printed form alone would complete for
nobody who did not already have the address on their clipboard, which is why
`components::address_field` matches the control's **name** as well.

## Changing something from the browser

**The server never reports a change back to the client that made it.** Reports
are stamped with the causing channel and `Msg::StateUpdate` drops its own. This
is the most common source of frontend bugs, and they look like: *the button does
nothing*, *the control undoes itself*, *it works everywhere except here*.

So a mutator on `Global` has **three** jobs, in order:

1. **Apply** to the local model.
2. **Emit** the topic (`port_changed`, `bus_changed`, `dca_changed`,
   `config_changed`, …) — the only announcement a local write gets.
3. **Send** the request.

`set_port_analyze` is the one to copy. A mutator is a mutator: this is not
per-entity.

- **Step 1 means the model as it is read.** `state::ById` keeps itself in
  `(order, id)` order because `values()` is drawn straight off. Reordering goes
  through `ById::reorder`; every other path ends at `sort` or `reindex`.
- **Knob-rate changes do not change this** — the coalesced re-broadcast is
  attributed and dropped, so the local copy is the *only* record.
- **Creating is the exception.** The server names the thing, so its report leaves
  **unattributed** (`SharedState::notify_created`) — every creation must go
  through it. Such an event names the one new thing rather than restating the
  chain around it. An add still has to open the gap locally
  (`api::open_chain_gap`), since the renumbering comes back attributed.
- Arrangement arithmetic is shared, not restated: `api::chain_destination`,
  `api::place_plugin`, `api::open_chain_gap`, `api::renumber_chain` over
  `api::ChainPlugin`. A chain is one run holding both sides of the fader, so a
  gap must be resolved against the run — which is why an add inserts rather than
  appends.

### The same mistake one layer down

**Never hand-write a list of the props worth redrawing for** in `changed()` — a
prop added later is simply absent from it. `Strip` uses a `Look`: everything it
would draw, read out of the model, compared with what it drew last. **Everything
`view` draws must be in the `Look`.** Because a component reading state it was
not handed gets no `changed` call, it must **subscribe** (`Listener`) and check
the change against itself first.

## Frontend

`crates/web/src` — the Yew SPA, its window manager, and the widget vocabulary
every surface is built from.

The one rule worth carrying everywhere: **the server never reports a change back
to the client that made it** — see *Changing something from the browser* above.

### Keep to the widget and form language already here

**Before adding a widget, look for the one that already does it.** The desk has
a small vocabulary on purpose and a second spelling of an existing control is a
cost paid by everyone who reads the page afterwards.

**A bus answers the two questions a port answers.** An audio `Kind`, which may
be `None`, and a `MidiEnabled` beside it; neither forces the other, and either
may be absent. A bus set up to carry nothing is allowed and greys - refusing it
would only mean making a bus nobody wanted on the way to the one they did.
Where a rule used to test what a bus "was made as", express it as what each end
is configured to carry: audio channels, plus one endpoint where messages are
enabled.

**A strip greys only where its channel is set up to carry nothing.** Not on what
routing delivers - configuring a channel is what you do before the route exists.
`Carries::configured` is the surface's reading; the `carries` the desk publishes
is the mixer's. The greying stays per control and is drawn rather than taken
away, a meter band is the one thing simply not drawn, and a DCA never greys at
all.

**The 11.52px chain-map and section labels stay.** Settled by the user
2026-09-07; they were read as legible and this is not a defect. **Do not
re-file them.**

**A `NumberSelect` shows its help only when it is `headed`.** The prop defaults
to false, so a `help` passed to one without it is never displayed anywhere - the
keyboard's velocity hint was unreachable for exactly that reason until the
channel picker beside it was added on 2026-09-07. Pass `headed` whenever the
picker carries help worth reading.

**Do not label a picker's face `Ch`.** It already means a mixer channel here -
the default ports are `Ch 1` to `Ch 4` - so a MIDI channel spelled that way
reads as the wrong thing. The keyboard's channel picker shows a bare number and
says which channel it is in the menu that opens.

**The short channel labels M, L and R are the same in every language.** Settled
by the user 2026-09-07. They are near enough a standard on a mixing desk, and a
translated letter would neither fit the space nor match the hardware beside it.
The full words stay localized. **Do not re-file translating them.**

Two rules that keep coming up because both have been broken more than once:

- **A list that manages something is a tight table, not a run of form rows.**
  `.data-table.actionable` in `_data_table.scss`, coloured interaction buttons,
  and a marked grip where a row can be dragged. Look for the existing class
  before writing a new one. **Take the grip from `_tracks.scss`**
  (`.tracks-grip`, `.tracks-head-grip`). This rule used to name `.plugin-grip`,
  which styled nothing and is gone: a controller's handle takes the row-action
  rule its neighbours already use, which carries the icon height along with the
  padding and the hover.
- **Long prose does not belong on the page.** A label is a few words and the
  explanation hangs off a `<Help>` beside it, or off a `<Note>`'s detail. A
  paragraph standing where rows go is read once and then in the way for ever.

### A menu row is `ui::MenuItem`, and it is not a button

A row in a menu renders as `<menu-item>`, an element of the page's own
vocabulary, so its text sizes against the menu rather than fixing itself. Always
build one through `ui::MenuItem`; never hand-roll the element. A `<button>` was
carrying four things for free that a plain element does not, and the component is
where they now live:

- `tabindex="0"`, so the row is a focus stop and `ContextMenu::walk` has
  something to move between. `walk`'s selector is
  `button:not([disabled]), [tabindex]:not(.disabled)` — a row that stops being
  focusable, or a disabled state spelled as an attribute rather than the class,
  silently kills arrow-key navigation and no test would notice.
- An `onkeydown` that clicks the row on Enter or space.
- `disabled` as a **class**, which also drops `onclick`. The `[disabled]`
  attribute does nothing on a custom element, so do not reach for it.
- The press treatment, via `menu-item`'s own rule.

`strip::MenuRow` is a builder over the same component for the strip's menu, and
is still the thing to copy for a row with an icon, a label and a test id. A
select's answers are rows too — `select::choices` renders `MenuItem`, because a
`<menu>` is where they stand.

### A form toggle is `<toggle>`, and `Toggle` is not `LinkToggle`

The press in a form that says whether something is on is a `<toggle>` element
built by `components::Toggle`, which carries the same four button behaviours
`MenuItem` does (`ui::pressable` holds the two both need). Two things to know:

- **The element needs `@include center`.** A `<button>` centred its own children;
  an element of ours does not, and a toggle holding a glyph and a word will lay
  them out inline and touching without it.
- **`LinkToggle` is the routing matrix's connection cell**, a `div.link-toggle`,
  and has nothing to do with `<toggle>`. It was called `Toggle` until the form
  one needed the name. Its class is pinned by around ten e2e selectors in
  `routing.rs`; the Rust name is not.
- **The bar idiom is a `<toggle>` whose press opens or clears, and never
  carries `pressed`.** `logs-folder` (`Logs::folder`) and
  `midi-monitor-all`/`midi-monitor-clear` (in `MidiMonitor::view`'s bar) are
  this shape. A press that changes what the window shows is not automatically
  a state-carrying one - only a press that can itself be *on* takes `pressed`.
- **`InlineToggle` is `<toggle>`'s sibling for a press standing outside a
  form** - matrix corners, window titlebars, a name that is sometimes pressed
  (`ControllerName`, undone with `toggle.controller-name-press` rather than a
  class on `<toggle>` itself). It shares `press`/`said` from `ui::pressable`
  on an element the form skin never claims, since undoing that skin
  (`min-height` especially) property by property does not fully undo it.
  `<inline-toggle>`, not a modifier on `<toggle>`.

### Space between things is `gap`; padding is the element's own inset

- **Never space siblings with padding or margin on the siblings.** The parent
  says `gap`, from `$padding-*`. A `gap` off the scale is a bug: the scale
  starts at `$padding-xxs` (1px) precisely so a hairline row separation has a
  name.
- **Padding is one value, or two.** One when the inset is the same all round;
  two when a box holds text, because a line of text is optically taller than
  its glyphs and equal insets read as pinched at the sides — `$padding-xs
  $padding-sm` is the house idiom for that. **Three and four values are always
  wrong**; if two sides genuinely differ, say which with `padding-block` and
  `padding-inline-start`, so the asymmetry is a statement rather than a
  position in a list.
- **A fixed-height control has no vertical padding to give.** `toggle`, `.btn`,
  `block` and `.input-text` take their height from `control-height`, so they
  are `padding: 0 $padding-lg` and uniform padding on them is not merely
  undesirable, it does nothing or breaks the height.
- **Some padding is alignment, not rhythm.** `help-body`'s `padding-right`
  reserves the scrollbar; `.rules-marker`'s inset matches a bordered field
  beside it; `.matrix`'s `padding-inline-start` reserves a column. These are
  structural and single-axis on purpose. Leave them, and say why on the rule.

### A context menu belongs to something, and says so

- **The icon is the thing, never an ellipsis.** Three dots say only that a menu
  exists. A strip's menu wears `StripTarget::icon`, a routing line's wears
  `End::icon`. Add an `icon()` to whatever the menu hangs off rather than
  reaching for `ellipsis-horizontal`.
- **A menu that belongs to one thing opens on that thing.** A strip has no menu
  button: right-clicking its name band opens it, and the band keeps
  `data-test="strip-menu"` so selectors still resolve. Browser tests reach these
  with `TestDriver::context_press_nth`, which `strip_menu` uses.
- **A section heading is not repeated inside what it opens.** `Select` takes
  `headed`; pass `headed=false` where a `menu-label` above the button has
  already said what the menu is, and put the `<Help>` on the heading.
- **Group openers by the window they open, not by subject.** The strip menu's
  rows once ran unheaded, and "Route in" and what is now *Feeds* both read as
  *what feeds this*. Wiring goes to the matrix, Mixers opens a desk, and the
  rows say *links* where they mean the matrix.

### `ContextMenu` reveals itself on a props change, and nothing else

`ContextMenu::rendered()` measures its anchor and takes the popover from
`visibility: hidden` to visible, and Yew calls `rendered()` again only when the
component's props compare unequal to the last render. **The first measurement of
a freshly mounted popover can legitimately come back `None`** - the anchor's own
ref is not linked into the DOM yet - and nothing in `ContextMenu` schedules a
retry. What retries is the parent handing it different-looking props next
render, which a plain `Callback::from` supplies for free by being rebuilt every
time.

So **memoizing a callback that ends up as a `ContextMenu` or `Confirm` prop can
remove the only retry there is**, and the popover then stays invisible for good.
That is why `on_forget` and `on_forget_cancel` in `main.rs` are deliberately not
memoized and carry a comment saying so - they gate a rare confirm dialog, not a
hot path, so stable identity buys nothing there. Either leave such callbacks
unmemoized, or make sure something else still varies until the popover has
actually been revealed.

This was measured rather than reasoned: a probe in `rendered()` showed exactly
one call for the mounted `Confirm`, reporting no anchor, and no second call ever
came. It is the second way the memoization work bit - the first being that
`VNode`'s `PartialEq` walks into a `NodeRef`, so anything carrying
`children: Html` compares unequal every render whatever you do to its callbacks.

### A field holds what is typed into it, not what it was handed

Yew writes a value it is handed straight into an `<input>` whenever the two
disagree - `Value::apply_diff` reads the live DOM value back and sets it - so a
**controlled field is retyped from its props on every render its component
makes**. In a window that repaints on its own that is not a rare race but the
normal case: the analyzer repaints every frame it is fed, and each repaint took
back the keystroke that had just arrived, which is why a range could be chosen
from the list and never typed.

So a field that is typed into keeps what is typed in state of its own, seeded
from the value beside it and resynced only when *that* changes
(`components::NumberField`). Everything else about a typed number - the range it
is held to, the unit it reads in, what the number means as a value - is
`components::Number`, which is what `Select`'s `custom` takes: the tail of a set
that is only nearly closed, drawn as a field under the answers and named after
the picker above it (`analyzer-range` gives `analyzer-range-custom`). A number
typed straight into a form row is the same `Number` with no picker over it.

**A field says what it is read in.** `Number::unit` puts the unit beside the
field (`unit-db`, `unit-hz`, `unit-frames`, `unit-seconds`, `unit-units`), so
nobody types 66 into a box and has to guess whether the answer is in decibels or
in frames. The tooltip is then free to say what the field is *for* rather than
what it counts in.

### How tall a glyph stands is the container's business

A menu draws the same tap picture at 1.1em in its header and 1.5em in a choice
row. Rather than select the glyph through its ancestor, **the container sets
`--menu-glyph` and the glyph reads it** (`.menu-glyph`, `.menu-tap`). Reach for
this whenever a shared child needs a different size in two places — it is
inheritance, so it survives the child moving, which a descendant selector does
not. `--lead-edge` on `toggle.segmented-row` does the same job for a colour.

### An icon is an element that names its glyph

A glyph is not a span wearing classes. The markup writes `<icon name="check">`,
and the stylesheets pick the glyph with `icon[name="check"]` (`_icons.scss`) -
attribute selectors over the generated heroicon names - rather than class rules;
`<flag code="US">` and `_flags.scss` do the same with country codes. **Every
modifier class stays a class** - `menu-glyph`, `danger`, `chain-add` and their
kind are unchanged - and a button that wants the glyph look holds an icon child
rather than wearing `icon` itself. The class audit counts `icon` unaccounted-for
now the class rules are gone, so `class="icon"` in the markup is a red test,
which is the failure it exists for.

`icon` is `height: 100%` with `aspect-ratio: 1`, so **a glyph takes its box from
its container and has none without one**. An icon inside an element that carries
no rule resolves to no height and vanishes - not drawn small, drawn not at all.

A controller's drag handle was unhittable for exactly this reason: the handle's
class was never styled, so the `bars-3` inside it collapsed and there was nothing
to grab, while the row's own `ondragover`/`ondrop` kept working, so a controller
could be dropped but never picked up and no test went red. The audit that found
it read the glyph as empty; it was not, and the missing rule was on the parent.
**When a glyph is missing, suspect its container before the glyph.** The fix was
`@include row-action`, which the sibling controls in that row already use and
which carries an explicit `icon { height: 0.9em }`.

### Seven elements set a font size; everything else names a ratio

`body`, `menu`, `strip`, `.matrix`, `.rotary`, `help-body` and
`.form-help-bubble` name an absolute `$font-size*` in pixels. **Everything
standing inside one of them names a ratio instead**, so text follows the box it
is in rather than fixing itself. There are seven ratios and no others:

    $text-xs .5   $text-sm .7    $text-detail .8
    $text-row .9  $text-base 1   $text-lg 1.25    $text-xl 1.6

Every step is a multiple of 0.05. **Never write a bare `em` in a `font-size`** —
if none of the seven fits, the answer is to pick the nearest, not to invent an
eighth. A `grep` for `font-size:` should turn up only these, `inherit`, the
reset's `100%`, and the strip-name `clamp`.

**`$text-note` was the eighth and was dropped 2026-09-06.** At `.85` it sat 6%
from `$text-detail` below it and 6% from `$text-row` above, where the closest
pair left in the scale — `$text-row` and `$text-base` — is 11% apart, and it
never shared a container with either neighbour, so it named a difference nothing
on the page could show. Its five uses went to `$text-detail`, except
`.window-title`, which reads as a title and took `$text-row`. **The test for a
new step is whether two of them can be seen side by side**, not whether the
number is free.

Two things to get right when adding one:

- **`em` resolves against the parent, not against the other rule on the same
  element.** `.entity-heading` at `$text-sm` with `.entity-heading.midi-group`
  overriding it needs `$text-base` to mean "the base", not `1.5em` to mean "undo
  the 0.7".
- **A leaf whose container is not the base picks the step that lands nearest
  against that container**, so it keeps its size rather than compounding down.
  `.filter-bar`, `.plugin-editor` and `menu-item` each establish a relative
  text base. Matrix filter names inherit the bar, not the matrix. The Gate chip
  explicitly overrides the later generic `.chip` reduction so its text matches
  the parameter beside it; `1em` is not redundant when it overrides another rule.
  Menu hints deliberately use a further `.9` of their row as subordinate text.
  Trace the parent and cascade before changing a ratio.

### Sends and Feeds, and the word that changed direction

*Sends* is what a strip feeds; *Feeds* is what feeds it. **`Feeds` therefore
means the opposite of what it meant before**, so any screenshot or note predating
that reads backwards. `Flow::Sends` / `Flow::Receives` deliberately keep their
names: the enum names a direction of audio flow, which does not change when a
label does, and renaming it would only trade a known mismatch for the next one.

A mixer is given over to routes **in place** rather than opening a window of its
own, so two mixers can each be aimed somewhere different. The bar across the top
is permanent and hideable, and it draws even when hidden and locked, because
while a mixer is given over that bar is the only way out.

### Four mechanisms that each cost a day

- **A captured pointer retargets the compatibility mouse events.** `click` and
  `dblclick` go to the capture target, so a double-click handler on the element
  that was pressed never fires - the piano roll's stems lost exactly this on
  2026-09-07. Resolve the element under the pointer with `elementFromPoint`
  instead of trusting the event's target.
- **`pointer-events: none` on decoration is silent when the decoration becomes a
  control.** No press arrives, nothing errors, and the handler looks wrong. The
  editor pane's keyboard was unreachable for this reason and nothing said so.
- **A press on something that cannot take focus raises no `blur`.** A range strip
  is focused as it is armed, so losing focus is the way out of the edit - but a
  press on an element that cannot hold focus moves no focus at all, and nothing
  disarms. `range_strip.rs` holds a document `pointerdown` listener while an edit
  is open, the way `control_menu.rs` does, and tests containment with
  `Node::contains` on its own `NodeRef` rather than with a selector: focusing an
  *ancestor* is leaving the strip, not staying in it, which is the question
  `query_selector` gets wrong.
- **A flex row does not need `flex-shrink: 0` to keep its height.** A flex item's
  automatic `min-height: auto` already floors it at its content height while
  `overflow` stays `visible`. The session picker's rows were argued to squash on
  the grounds that `min-width: 0` guards the wrong axis and no `flex-shrink`
  exists in `_context_menu.scss` - all true, and it does not matter. Measured,
  every one of twelve rows holds its height with the picker genuinely
  overflowing.
- **Before blaming a value for being too large, check whether the smallest
  instance fails too.** A reading clipping in a narrow panel looked like a type
  scale compounding against its container; the plain `.form-value` beside it, no
  size override, overflowed in exactly the same way. **A size cannot explain a
  failure that happens at every size.** What was missing was `overflow-wrap`,
  and it was missing everywhere `.form-value` is used, which is why the fix
  belongs on the shared rule.
- **A row is written on a session change, not on every context update.** Joining
  a session with a mixer already open left that session's windows menu empty: a
  window's key does not change across a join, so Yew keeps the component alive
  and `create`'s one call to `ensure` never runs again. The obvious fix
  over-corrects - calling `ensure` on every `SetMixView` also fires when a mixer
  is *moved out* of a session and writes its row straight back - so the write is
  gated on the session id actually changing. **Two symptoms, one cause, and they
  looked unrelated**: a correct title beside an empty menu is what a missing row
  looks like from outside, because `name_of` defaults a missing view to the empty
  name while `listed()` returns only rows that exist.

### A view is called far more often than it is written

`view` is on the meter frame, on every pointer event of a drag, and on every
state change a component listens for. A desk with thirty strips metering at
sixty frames a second is calling it thousands of times a second. Everything in
it is therefore paid at that rate, and the rule that follows is: **a view reads
and assembles; it does not build.**

Amortize to the greatest degree possible. What that means in practice:

- **Anything that does not vary with what is drawn is made once and cloned.**
  `create` is the place, `changed` is the place when it varies with a prop.
  `strip::Presses` is the pattern to copy: every callback a strip needs, built
  once, cloned per render. A class list, a window's key by kind, a matrix
  cell's press memoised by cell are the same move.
- **`AttrValue` over `String`.** It is `Rc`-backed, so a stored one is a
  pointer clone at render where a `String` is a fresh allocation. An attribute
  whose value is a constant, a prop, or an enum's name should be an
  `AttrValue` held on the component, never a `.to_string()` in the markup.
  `data-midi={props.midi.to_string()}` allocates a two-byte string sixty times
  a second to say the same thing every time.
- **`format!` in markup is an allocation per render.** It is unavoidable where
  the number genuinely changes each frame - a meter's `height: {n}%` is that -
  and unacceptable everywhere else. Where it does change, keep the string
  small and build no more of them than the frame needs.
- **Collections are reused, not rebuilt.** A `Vec` or a `HashMap` assembled in
  `view` is allocated and dropped every frame. Hold it on the component and
  clear it, or precompute it in `update` where the change that invalidates it
  arrives.
- **Iterate into the markup rather than collecting first.** `html!` takes an
  iterator; `collect::<Vec<_>>()` in front of one buys nothing and costs a
  heap allocation.
- **In a function component, memoize what a struct component would have built
  in `create`.** `Callback::from` in a function body allocates a fresh `Rc`
  every render, and `Callback`'s `PartialEq` is a pointer comparison - so a
  callback passed down as a prop is unequal to last render's, the child's props
  compare unequal, and **the child re-renders even though nothing about it
  changed**. `use_callback` and `use_memo` are the function-component answers,
  and are the counterpart of the `ctx.link().callback` rule above. The tree has
  tree stood at 121 `Callback::from` against no `use_callback` at all and is now
  88 against 43, and **most of the remainder is not convertible** - see the four
  positions below - so count what is left before assuming there is a sweep in
  it.
- **A request whose effect you are about to ask about must be waited for.** The
  desk answers the heavier requests off a blocking task - setting a take aside,
  taking one back, removing one - and awaiting that task yields, so a question
  sent immediately behind one can be **answered before the work it asks about has
  happened**. The answer is not stale in any way the browser can see: it is a
  correct reading of a desk that has not done the thing yet, and it sticks,
  because nothing asks again. Send the second request from the first one's
  completion rather than beside it - `Global::when_done` is that shape. This cost
  a restored take that stayed in the removed-takes list until the window was
  reopened, and it showed up as a test that passed alone and failed in a full
  run.
- **A port names the controllers that read it.** `api::Controller` says what a
  controller *is* - its name, colours, protocol, whether it is told back - and
  nothing about ports; `api::Port` carries `controllers`, a **list**, because a
  port may be joined to as many controllers as somebody gives it and each reads
  what crosses it in its own protocol. Ask the port, never scan the controllers.
  A controller supplied at startup (only tests do this) has its ports made for it
  by `Application::with_controller_ports`; a desk's own come back from the
  database already saying so. See *A controller, its protocol, and the ports
  that name it*.
- **The playhead rides on the samples packet, so a window that draws it redraws
  on the meter frame by construction.** `SamplesBody` carries `transport`
  alongside the levels, and `app.rs` absorbs it into `GlobalTransport` **without**
  emitting `transport_changed`: the redraw that moves the playhead is the samples
  context bumping. `TransportChanged` is only raised for a *command* - play,
  stop, seek - so nothing else is coming while the tape rolls. **A window on the
  frame that appears to read only a sample rate is therefore not necessarily
  free to come off it**: check whether it draws the playhead first. The tracks
  window and the transport bar both do, and both keep their frame. The plugin
  editor does not, which is why it could be taken off the frame outright rather
  than amortized.
- **A memoized callback holds a stale `UseStateHandle`, so never read the value
  through one.** `use_state` hands back a snapshot of that render's value, and
  `use_callback(deps, ...)` rebuilds only when `deps` change - so
  `use_callback((), move |_, ()| open.set(!*open))` reads the value from the
  render that built it, for ever. A toggle written that way opens once and then
  sets `true` on every press. Setting a constant (`open.set(false)`) is safe;
  reading is not. Put the value in the deps and take it from the closure's
  second argument instead: `use_callback(*open, move |_, now| open.set(!*now))`.
  The `Toolbar` memoization was written exactly that way and very nearly kept
  it: the Windows button opened its menu and could never close it, and it read
  as correct because every other way out of that menu sets `false` rather than
  toggling, so only the one press was dead.

  **The handle is only the loudest case; the rule is every captured value.** A
  memoized closure freezes *everything* it captures at the deps it was built
  with, so a plain `let empty = props.value == Color::EMPTY;` computed in the
  body goes stale in exactly the same way. `color_input.rs` puts `empty` and
  `shown` in its deps for that reason. The question to ask of each conversion is
  not "does this read a hook" but "does this read anything that changes between
  renders" - and if it does, that thing belongs in the deps.
  **The unit tests cannot see it and neither can a reading that only checks the
  deps are "right"** - the deps were empty and the closure looked pure.
- **Moving a scoped rule onto a bare class can lose the cascade, and no test
  will tell you.** The whole technique of the child-selector work is replacing
  `.parent[state] > .child { ... }` with a class on the child - but the scoped
  selector was winning on *specificity*, and a bare class competes on
  *order* with every other single-class rule. `_matrix.scss` is imported before
  `_mix.scss`, and `_mix.scss` declares `.meter { position: relative }` and
  `.chain-power { @include bare-button; }`. So `.run-meter { position: absolute }`
  and `.run-effect-power { inline-size: 1.5em }` both silently lost: the matrix's
  meters stopped being absolute, and the power button grew until it squeezed the
  effect's name to nothing. **The e2e suite passed 267/0 through both.**
  Compound the new class onto the one it must beat - `.meter.run-meter-column`,
  `.chain-power.run-effect-power` - which keeps the rule on a single element and
  so still has no hierarchy in it. An element selector needs no help: a class
  beats `line-meter` whatever the order.
- **A dock's rendered width and its hit band are one number, written twice.**
  `dock_target_at` decides which dock a drag is offering itself to by measuring
  a band in from the row's edge, and that band is meant to *be* the dock's own
  width. So a floor applied to one has to be applied to the other: the first fix
  gave the render `min-width: MIN_DOCK_WIDTH` and left the band computed from
  the share
  alone, and a 20% share on a 1280px viewport is 256px against a dock drawn at
  320px. The 64px of dock outside its own hit band is live: a pointer there is
  over the drop region and the code says it has left the dock, so the preview is
  withdrawn under the cursor. Nothing goes red until a test aims at the region's
  far edge, which is what `mixer::a_drop_region_stands_where_the_window_would_land`
  does.
- **Subscribe narrowly.** `Global` is an `Rc` with a listener per entity
  (`on_ports`, `on_buses`, `on_dcas`) precisely so a component re-renders for
  its own changes and not for every change. Listening to more than you draw is
  the most expensive mistake available here, because it multiplies every cost
  above by how often anything at all moves.

- **Reach for a static before a cache.** `data-midi={props.midi.to_string()}`
  allocates a `String` to say `"true"`; a `&'static str` says it for nothing and
  leaves no field to keep in step. A cache is what a genuinely computed value
  needs, and it is a cost of its own - something has to invalidate it.
- **A callback that captures a value cannot be held; one that carries a question
  can.** The timeline's wheel captured the span, so it could not outlive a zoom;
  it carries a fraction now and the view multiplies. The clock's press captured
  the reading it would open with and carries `EditHere` instead. A take's press
  carried `draggable`, which the view had to look up and `update` could look up
  itself. Each of those turned a per-frame allocation into a held one, and each
  reads better besides.
- **Key a cache on its inputs, not on a message to drop it at.** A take's
  tooltip is held beside the take's place, length, rate, lane name and width
  mismatch. Dropping it on `Msg::Changed` would have been simpler and wrong:
  that message carries the transport, so it arrives at nearly frame rate and
  would have thrown the cache away about as often as it was filled.
- **Four positions a hook cannot go, so a callback stays `Callback::from`
  there.** Inside a `map` over rows, inside a factory closure the body calls
  more than once (`clock.rs`'s `option`, `help.rs`'s `turn` - both read as
  top-level because of how they are indented), inside an `if let`, and **after
  an early return**. That last one is not a style question: a render that takes
  the early return registers fewer hooks than one that does not, which is the
  abort described under *A diagnostic that says nothing*. `help.rs` is the file
  to leave alone - its two are below the return.

The measurement, when it is not obvious which of these is costing: the frame is
the budget, and a view that cannot be read in a profile is one that should have
been split.

### Where a `>` is right and where it is a trap

`crates/web/style` went from 140 child selectors to 116 and the twenty-seven
that reached a shared glyph are gone. The distinction is worth keeping, because
most of the remainder should stay:

- **A `>` is right** where a container lays out its own direct children
  (`.segmented > .btn`, `row > block:not(:last-child)`) or a component styles
  its own anatomy (`line-meter > .cover`). Of the original 140, 19 are
  positional and cannot be classes at all, 3 are universal slots, and the rest
  are anatomy or layout slots.
- **A `>` is a trap** where it reaches a **leaf that can be wrapped** - a glyph.
  The day somebody nests it one deeper the rule stops matching and nothing goes
  red.

**`_glyphs.scss` is the answer and it already exists.** It is used after
`_icons.scss` and `_taps.scss` precisely so a one-class glyph rule wins on
source order, and its own comment says so. Read it before inventing a mechanism.
Two things that bite beside the cascade trap recorded above: **`--icon-color`
cannot be inherited from a parent**, because the `icon` element declares it on
itself, so anything keyed on a parent *state* has to name the glyph class
(`block.link.active .block-glyph`); and **a shared child wanted at three sizes
takes a custom property**, not three classes - `tap_glyph` reads `--body-tap`
and two containers set it.

**Ask whether a rule can match before converting it.** `.form-label > icon`
matched nothing at all - the only icon near a form label is the `Help` glyph and
that sits inside `.form-help` - and was deleted rather than converted.

### What sizes a glyph, and what an edge answers to

Three rules from one commit's fallout, `4af3dbb3`, which cost six reports.

**A border override does not remove a ring.** When an edge is converted from
`border` to `@include ring(...)` it becomes a box-shadow, and every `border: 0`
and `border-color` written to undo or recolour that edge stops working in
silence. A box-shadow answers to `box-shadow: none` and to nothing else -
`.chip-dashed` already spells it that way. That commit converted eight rules and
left `toggle.toolbar-item` wearing the edge it had spent a line removing. **Grep
for `border` overrides on the same selector family before converting one.**

**An icon fills its container, so a control's vertical inset sizes its glyph.**
`icon { height: 100% }` means two different things depending on whether the
parent's height is definite: in a `.btn`, which states `height`, it resolves to
the full control height; in a `toggle`, which states only `min-height`, it
resolves to nothing - which is why every glyph in a toggle is stated in `em` and
why `_glyphs.scss` exists at all. **The two mechanisms scale differently**, a
padding-derived glyph being fixed in px and a toggle's in `em`, so they agree at
exactly one font size and padding can never make the two skins match. Only an
`em` height can: `:where(.btn, toggle) > icon { height: 1em }` says the default
at bare-element specificity, so every glyph class still outranks it.

**A control whose only content is an icon is square** -
`.btn:has(> icon):not(:has(> :not(icon)))`, with `@mixin square-control`. "Only
an icon" means no non-icon *element* child, which is the safe direction: an
empty or hidden `<span>` keeps a control its natural width. But **a text node
has no selector**, so `<button class="btn"><icon/>{"Text"}</button>` would be
squared over its label. Wrap a label in a `<span>`.

### The piano roll has no editing mode and should not grow one

The roll is drawn live in the lane, and the larger editor is another view of
the same gestures, not a mode that makes a take editable. Double-clicking any
track opens it, even an empty or audio-only track; a double-click in empty
editor space creates its first MIDI take and note. Requiring an existing MIDI
take would make importing or recording a prerequisite for drawing one.

The settled divider position belongs to `TracksConfig`; only the pointer's
in-flight position belongs to the open editor. Closing the pane or reloading
must not discard a layout choice.

A note in a shared recording is edited from the part containing its onset.
Later parts draw a clipped continuation, not another editable note: selecting
the tail must not delete an unseen head across a razor cut. Selection, previews,
quantize and server validation all use that boundary. Quantize visits a recording
note once; a stale removal refuses the gesture, and collisions preserve the
displaced notes in history so undo restores what was actually there.

**A partially failed undo keeps its successful file changes.** Settled by the
user on 2026-09-07: only the failed parts remain retryable, and the inverse must
describe what actually changed. Do not attempt more file writes to roll back
successful parts after an I/O failure. The same rule applies to redo.

A failed note-file step defers later changes to that recording for the same
press, including across nested batches. Other recordings can continue. Otherwise
a dependent addition could displace the note a failed removal still names,
making the promised retry stale. Successful inverses and unapplied remainders
occupy opposite sides of the history cursor. At the depth limit, preserve both
halves of the current press; evict the far redo tail if the oldest slot is one
of those halves.

File publication and remembering its inverse are one serialized transaction.
Synchronous take edits may still remember meanwhile, so an in-flight history
claim follows its original slot through truncation and eviction rather than
trusting a saved cursor index. Clearing or restoring history cancels the claim;
completion must not resurrect the discarded list.

Note rewrites stage a unique sibling file and rename it over the original only
after writing and flushing succeeds. Truncating the live file would make a failed
write destructive. Cleanup targets only that staging file and warns if it fails;
this is not a power-loss durability guarantee. Partial and failed history
outcomes are reported in Logs, not through a separate attention notification.

What a modeless roll costs is discoverability, and that is what the velocity
lane and the `tracks-notes-gesture-*` lines on the lane's own menu are for.

### Splitting a file that has grown too big

Three of these have been done - `shared.rs` 7475 to 2705, `window.rs` 7122 to
about 4000, `tracks.rs` 5245 to 2764 - and what they have in common is worth
more than any of the three.

- **Sort the methods by what each is *about* before opening the file**, then
  diff the names you find against the sort. That is what turned one of them into
  a single block move of 968 lines with no other change, and it caught three
  methods every hand-written list had missed.
- **What stays is the point, and belongs in the commit message.** `window.rs`
  keeps the window *identity* group because `impl Component` reaches for it
  constantly; `shared.rs` keeps the notify, session and PipeWire bookkeeping
  because none of it belongs to one entity. A reader's first question is why the
  file is still large.
- **Ask what the split cost in visibility, both times.** One split widened ten
  items and put nine back once their callers moved into the same file; another
  widened 44 and put back **zero**, because `impl Component for Tracks` never
  moved and the four seams call each other constantly. **The seams were
  independent of the component, not of each other**, and the honest report is
  the one that says so rather than finding a number to put back. The answer
  differing is the information.

## Reaching the desktop

The tray, `livemix --install`, one instance per session, the D-Bus bindings all
three share, and starting with the session are in
**`.claude/rules/desktop-integration.md`**, which loads with `crates/systray`,
`crates/instance`, `crates/autostart`, `crates/browser` and
`crates/livemix/src/install.rs`.

## Where livemix listens

`api::ServerConfig`, the `server` config row, `ConfigScope::Global`. `bind` is an
`Option` whose `None` means "however the process was started".

**The default is a port nobody chose** — `--bind localhost:0`. Nothing needs to
know the number: the tray, the desktop entry and re-running `livemix` all open
the UI. It is logged at startup.

**It is the one setting that cannot be applied while livemix runs**, so:

- `main` reads the row before binding (`livemix::server_config`, which opens the
  database, reads one row and closes it).
- What was resolved is handed in as `with_launched_bind` and reported as
  `ServerEvent::launched`, beside `bound` and `addresses`. **Clients compare the
  stored row against `launched`, never `bound`.**
- `api::RestartRequest` closes the gap, answered by `Stopping`. **A restart is
  `exec` on unix and a spawn everywhere else** (`main::restart`), and the spawn
  is only safe after `blocking::shutdown`: the port and the `instance` pipe have
  to be closed before the replacement exists, or it hands its launch back to the
  process that started it.
- The settings Server page stores and does not apply; `ui/relocate.rs` follows
  livemix with a websocket probe against `/ws`, then navigates. A probe, not a
  fetch, because CORS answers a fetch. Where the page cannot follow it says so.

livemix has **no authentication of any kind**, so a non-loopback bind is a
warning on the page. `Bind::is_local` reads a non-address host as *not* local.

**`livemixctl` asks the running mixer instead** (`crates/cli`, `locate.rs`), and
deliberately not this row: what is stored is where livemix was *told* to listen,
which is only where it is when a fixed port was stored at all, and reading it
means a connection pool and a schema migration for one row that is usually not
there. What does know is the process, and it already says so — the tray
publishes the URL its Open entry goes to (`se.tedro.Livemix.Tray`, `Url`,
generated as a *client* from `crates/systray`'s own interface file). Said
(`--url` / `LIVEMIX_URL`), then asked, then guessed (`locate::DEFAULT_URL`, the
port the settings window suggests). The tool is a lib and a thin binary, so its
own tests reach a real livemix started in-process on a database in memory,
exactly as `crates/e2e` does.

## The log

`crates/livemix/src/logging.rs`. Every run writes a file, whatever the platform
and whether or not there is a terminal to print to — a desktop launch has none —
one file per run, with the last few pushed down beside it. `RUST_LOG` names
targets, and **a target named without a level is an *addition* to the default
rather than a replacement for it**.

**And the tail of it without a filesystem.** The last `KEEP_LINES` lines are also
kept in memory by a `Layer` under that same filter, which the `Logs` window
reads: on Windows the file is a path nobody has seen, and over the network it is
on the wrong machine entirely. Same events and same filter, so the ring is the
file's tail rather than a second log, and `api::LogsResponse::missed` says how
much of the run has already rolled out of it.

**It is asked for, never pushed** (`api::LogsRequest`, polled once a second by
the one window showing it), and not only because nobody is reading it most of the
time: **a broadcast log can feed itself**, since a failed send is something
livemix logs. A poll's own lines land in the ring for the *next* poll, which
happens because a timer said so.

There is one subscriber per process, so the ring is the process's — which is why
the browser suite installs `logging::collector()` beside its own formatter, and
what lets a test log a line and watch it arrive in the window.

## Panicking is banned

**No `unwrap`, no `expect`, and no panicking operation of any kind in code that
ships.** Not on the audio thread, not in the server, not in the browser, not in
a helper that only ever gets called from a place you have checked. This is a
ban, not a preference: a new one wants a reason written down and the reason has
to be better than "it cannot happen here".

The reason it is a ban rather than a style note is what a panic costs in each
of the three places livemix runs:

- **On the audio thread it takes the desk down mid-cycle.** There is no
  unwinding back to a good state from half a rendered buffer; the process dies
  with a live signal on it, and whatever was being recorded stops there.
- **In the server it takes every connected browser with it**, and the thing
  that panicked is almost always the thing best placed to say what was wrong.
- **In the browser it is worse than it looks.** A panic in wasm aborts the
  module: the page does not recover, it stops. There is no "this component
  failed" - the whole desk goes blank, mid-gesture, with the reason in a
  console nobody has open.

**What counts as a panicking operation**, since only the first two are spelled
with the word:

- `unwrap`, `expect`, `panic!`, `unreachable!`, `todo!`, `unimplemented!`.
- **Indexing and slicing.** `xs[i]`, `&xs[a..b]`, `map[&k]`. Use `get`,
  `get_mut`, `get_disjoint_mut` and the slice methods that answer with an
  `Option`. This is the one that actually bites on the audio path, where a
  buffer length and a channel count come from two different places and are
  equal until the cycle a device is reconfigured.
- **Integer division and remainder by a value that can be zero**, which on a
  desk is any count read off a configuration: channels, buckets, a bus width.
- **Slice methods that assert a length** - `copy_from_slice`,
  `split_at`, `chunks_exact` on a remainder, `try_into` on a fixed array
  unwrapped afterwards.
- **Arithmetic that overflows.** It panics in debug and wraps in release, which
  is the worse of the two failure modes because the tests see one and the user
  sees the other. Say which you meant: `checked_`, `saturating_` or `wrapping_`.

**What to do instead**, in order of preference:

1. **Make it unrepresentable.** Most `unwrap`s answer a question the type could
   have answered. A lookup that cannot fail wants the value passed in rather
   than the key. This is the fix that stays fixed.
2. **Return the error.** The server is on `anyhow` and the audio path has
   `Result` through it already; a `?` is shorter than an `expect` anyway.
3. **Answer with a default and say so.** Where there is a sane answer - an
   empty slice, a zero level, a strip that draws as unnamed - take it and log
   at `warn` once. A desk that keeps mixing with one channel drawn wrong beats
   a desk that is gone.
4. **In the browser, render the failure.** A missing context is a bug in the
   tree above, and a component that draws "this could not be shown" leaves the
   rest of the desk usable and the report readable. `ui::ErrorBox` is the shape
   of it, and `web::ctx`'s `use_ctx`/`link_ctx` are how a context is reached:
   both fall back to `ContextFallback::fallback()` and log once per type instead
   of panicking.

**Tests are exempt**, and only tests: a test that cannot get its fixture should
fail loudly and say which fixture. `crates/livemix/src/mixer/tests.rs` and the
`testing.rs` helpers beside it are where the `unwrap`s live and that is right.
A helper reachable from a non-test build is not a test.

**The exempt crates are exempt from the ban too, for now**: `pod`,
`pod-macros`, `client`, `protocol`, `zerocopy` and `system`. They are the
PipeWire stack and may be published separately; changing their error handling
is its own piece of work, not something to do in passing.

**The ban is enforced by a test, not by a count.** `panic_ban.rs` in both
`crates/livemix` and `crates/web` walks the crate's own `src` at test time,
skips test code, and fails on any remaining panicking call. livemix's allow-list
is empty. web's carries the exceptions that were argued rather than assumed: the
boot-time logger panic, `ui/markdown.rs`'s provable `unreachable!`, and
`components/eq.rs`'s descriptor lookup.

**That last one is settled and should not be re-filed.** `eq::param` unwraps the
`Option` from `descriptor(PluginKind::Eq).param(index)`, and three separate
bounds hold it: `eq::bands` clamps a stored count to `MAX_BANDS`,
`Plugins::section_of` clamps a stale `Section::Band` back to `HighPass` the
moment it no longer fits, and the table is sized to cover every field of every
band. It carries a proof comment and sits on the allow-list with that reason.
Re-file it only on new evidence - a fourth bound going missing, or a caller that
reaches `eq::param` without one.

**`crates/dsp` is clean, and its reported "38 sites" were never real.**
`descriptor.rs` and `biquad.rs` contain no panicking operation in production
code; both files are dense with `&'static [ParamDesc]` signatures and static
table literals that read as indexing to a pattern matcher. Two sites looked live
and both resolved to proofs: `ParamDesc::choice`'s `names.len() - 1` is a
private `const fn` with no runtime path through it, and `eq::band`'s index
arithmetic is bounded by `MAX_BANDS` at all 34 call sites. **Worth remembering
the next time a count in a document is used to size a job.**

## Conventions

**The sparse-comment policy below is for this application's own crates. It does
not apply to `dsp`, `midi` or `realtime`**, which are reusable libraries meant to
be published and read by people outside this repository. Those get proper public
documentation: every public item documented, what it is for and what it assumes,
not just the decisions a colleague would otherwise re-litigate. The reasoning
that justifies terseness here - that the reader has the rest of the tree to hand -
is exactly what a published crate's reader does not have.

Editing those crates is allowed. It is the documentation standard that differs,
not the permission.

- **Only types and functions carry comments.** Not fields, not enum variants,
  and not statements inside a function body. The code already says what it is
  doing, so a comment restating it is a cost paid on every read.
- **`.fill` only works inside a row.** It is `flex: 1` with a `flex-basis` of
  0, so it grows along whatever the parent's main axis is - the width, in a
  row. Dropped straight into a bare `<menu-group>`, which is a column, the
  basis becomes vertical instead and the button collapses to its own line
  height - 25px where its siblings are 32px. That was a real defect that
  shipped. Two producers hold this today: `block_row([...])` (`components::block`,
  a fused run of `<block>`s - it was `row([...])` until `<row>` itself became
  the generic layout primitive) and the new `<row>`/`<column>` elements
  (`components::layout`), which carry the same rule. Put a filling button in
  one of those, the way every other one already is.
- **`<row>`/`<column>` are the gap-based layout primitive**, introduced
  2026-09-03: `display: flex; gap: $padding`, row across or column down,
  `.gap-sm`/`.gap-lg`/`.gap-none` for a gap other than the default,
  `.center` for `align-items: center` instead of stretch, `.wrap` on a row.
  **Those five modifiers are the whole vocabulary and it is closed.** A gap
  outside them - `$padding-xxs`, or the em-based `$text-gap-*` family - stays
  a scoped override on the element's own class, which outranks the bare
  `row {}` it sits on; it does not become a sixth modifier. Nine families
  adopted it in one wave the same day and `_flow.scss`'s older
  `.rows`/`.columns` retired into it. **When a wrapper takes the element its
  class gives up what the primitive now provides**, and is deleted outright
  when nothing else is left - a class still declaring `display: flex` beside a
  `<row>` is the duplication this replaced. What stays out: the routing matrix
  (`UI_COMPONENTS.md` §7), grid layouts, single-child `@include center`,
  `.segmented`'s fused edges, and classes which must supply their own display
  context. The settings page chooser has its own class; it shares the
  `page-selector` visual mixin with tabs, not their draggable `.tab` identity.
- **`expect` over `allow` for a dead-code allowance**, because `expect` goes red
  once the allowance stops being needed and `allow` sits there for ever after
  the thing it excused has gone. **The exception is an item used only by its own
  tests**: the lint fires in a normal build and not in a test build, so `expect`
  is unfulfilled under `cargo test` and warns - `set_smoothing_nanos` in
  `gain_smoother.rs` is that case and keeps `allow` with a reason. An allowance
  that has gone stale is not a small thing: two of three items once listed as
  having no caller had five and one respectively, and had they been `expect`
  they would have said so the day it stopped being true.
- **Short and to the point.** One line for most things. A type that genuinely
  needs a paragraph gets a paragraph, and that is the exception, not the house
  style.
- **No narration inside a function.** If a step needs explaining, the
  explanation goes on the function - and usually the step wants a name rather
  than a comment, so pull it into a named binding or a small function and let
  the name carry it.
- **Write comments in plain language.** Say what you mean the way you would say
  it out loud. Skip the ornate phrasing, the rhetorical questions, the bolded
  pronouncements and the aphorisms; they read as clever the day they are written
  and as noise afterwards.
- **Name a function rather than cite a line.** A merge that adds or removes a
  `use` shifts every number below it; one sweep did that across 63 files at once
  and made every line number in the item list wrong on a single afternoon. The
  same goes for counting: **count by parsing, not by grepping** - skipping whole
  `#[cfg(test)]` items rather than stopping at the first one, and resolving SCSS
  `&-suffix` nesting, changed two answers of one survey materially.
- **ASCII only in comments and commit messages.** No em dashes, curly quotes or
  other high unicode. Use `-` or a comma, and `"` for quotes.
- **Never delete a doctest.** A fenced block in a doc comment is compiled and
  run. Trimming the prose around one is fine; removing the fence is not.
- **An assertion has to be able to go red against the fault it names.** Check
  that what it reads actually varies with the bug. Three ways this fails
  quietly: `opacity` does not inherit, so asking a child for its opacity reads 1
  whether or not an ancestor is fading it; an uncoloured session leaves the
  `--port-*` properties unsaid, so every colour comparison holds trivially; and
  **a bare word in a selector is an element name, not a role** - `status .icon`
  matches an element called `status`, and the page renders
  `<span role="status">`, so the selector matches nothing and the count-zero
  check under it passes for ever. That last one was guarding the only signal on
  the page that a request had been refused. All three shipped as green tests
  that named a fault they could not see.
- **`@use` order in `style.scss` decides ties.** A rule answering another file's
  class is written one class deeper on purpose - `_sessions` is used before
  `_context_menu`, so a rule of equal rank there loses on source order alone.
- **Stylesheets get essentially no comments.** SCSS carries a note only where
  something is genuinely hard to see from the declarations - a rule that looks
  like a mistake and would get "fixed", or one whose effect is somewhere else.
  Two or three lines, on the rule. Nothing on the ordinary ones.
- Prefer `ctx.link().callback(...)` over `Callback::from(...)`.
- Shorthand props (`{onclick}`) when the local name matches.
- **A `thread_local!` inside a generic function cannot be keyed by the type
  parameter.** Either it fails to compile, or - worse - if the declaration does
  not mention `T` it silently becomes one shared slot for every `T`. A per-type
  cache has to be type-erased: `HashMap<TypeId, Box<dyn Any>>`, as
  `web::ctx` does for its context fallbacks. Found while memoizing those.
- **`view` is not where things are built.** A render is paid on every pointer
  event of a drag and every meter frame, so anything not varying with what is
  drawn is made once and cloned: `strip::Presses` in `create`, a meter's class
  list, a matrix cell's press memoised by cell, a window's key by kind. See
  *A view is called far more often than it is written* for what to amortize and
  how.
- **No `unwrap`, `expect`, or any other panicking operation outside tests.**
  Indexing, slicing and division by a configured count are panicking operations
  too. See *Panicking is banned* above.
- **A press carries what it is *on*, never what it would set** —
  `Msg::ToggleMute`, not `Msg::SetMute(!mute)`. Read the model in `update`.
- **In a strip's menu, a press that *opens* something is a row; a control that
  *sets* something stays a block.** The openers at the top — what the strip is,
  the two wiring presses, its rules, what is stored, the pair saying what is on
  the other end — are `menu-item` rows built by `strip::MenuRow`. Polarity,
  trim and balance and the two tap points are the widgets the rail carries given
  more room and their names, and they are deliberately not rows. Recorded so a
  later sweep does not "finish" the conversion.
- **`l10n.text` is interned** (a lookup is a pointer clone); `l10n.msg` is not.
  Verified 2026-09-02: `text` resolves once per language into `Inner::resolved`
  and returns `AttrValue::clone` thereafter, so its ~890 call sites are nearly
  free. `msg` runs Fluent formatting and allocates a fresh `String` on **every**
  call, because a message with placeables cannot be cached under its key alone -
  so a `msg` in a `view` is paid on every frame. See *A view is called far more
  often than it is written*.
- Use explicit enums over sentinel values.
- `musli`: enums are usually `#[musli(Text, tag = "type")]` with explicit
  `name = "..."` per variant.
- Integer-stored values reserve `0` as an "unknown/never written" sentinel
  decoding to a safe behaviour. `Kind` and `Insertion` do this: both have an
  `Unknown` variant first, so a zero decodes to it rather than to the `#[default]`
  (`Kind::Mono`, `Insertion::PostFaderEffects`).
- **`Direction` is the exception, and it is deliberate.** It has no `Unknown`,
  binds as **1 for input and 2 for output** so that zero is not a valid value at
  all, and its `from_column` falls back `_ => Direction::Input`. That fallback is
  *not* safe and is not meant to be reachable: the schema says so where the table
  is defined - "a keyed row that failed to load would leave a port an *input* by
  accident, and an input is on the other side of the machine rather than
  differently configured." That is why `ports.direction` is a `NOT NULL` column
  rather than a keyed row, and why `port_plugins.kind` is a `TEXT` column read by
  the loader for the same reason. Do not "tidy" `Direction` into the pattern
  above, and do not move it into keyed configuration; the whole point is that it
  cannot be absent. MIDI support has a safe default and belongs in keyed
  configuration: an unwritten switch is off.

## Who is working on this

livemix is usually worked by several sessions at once: **one lead in the main
checkout, and a configurable number of workers, each on a worktree of its own**
under `.claude/worktrees/`. `.claude/skills/livemix-team/` holds the whole of it
— run `/livemix-team`; `git worktree list` says where everyone is.

Two facts from it are worth knowing wherever you are, because they decide what
you are allowed to do rather than merely how the team is arranged:

- **Only the lead writes AGENTS.md and only the lead merges to main.** Not a
  convention: a worktree-isolated session's writes to the shared checkout are
  refused, and its git operations against it are too. A worker sends the lead
  the text and the lead writes it in. Open work is tracked on the Hermes
  kanban board (`hermes kanban`, board `livemix`), not in a file in the repo.
- **Ownership is by worker, not by branch.** Each open item on the kanban
  board names the worker that owns it; claim an unowned item by naming yourself
  on it before starting. Which branch a worker is on is live state and is
  deliberately not recorded - read it off `git worktree list`. A branch name
  appears on the list only as part of a finished item's history, beside the SHA
  that landed.
- **Two files take one writer at a time**, and this constrains who can work on
  what more than difficulty does: `crates/web/src/components/tracks.rs`, and
  `crates/web/locales/en-US.ftl` - `git commit -- <path>` takes the working-tree
  version, so it arbitrates nothing. Everything else is free.
- **Whole-project runs are the lead's** — `cargo test --workspace` and an
  unfiltered `cargo test -p e2e`. The sessions share one target directory and
  one lock, so a sweep launched from a worktree fights every other worker's
  build. Workers run `cargo test -p <crate> <filter>`, `cargo test -p web`, and
  filtered e2e runs for their own item.

If you are a single session working alone, none of this constrains you; it is
here so that a session that *is* one of several does not have to discover it.

## Building and running

For reference only — **the user runs these**:

- Server: `cargo run -p livemix --features bundle`. The default bind is
  `localhost:0`, so a dev server needs `--bind localhost:8140` for Trunk.
  Optional features: `bundle`, `timings`.
- Dev UI: `trunk serve --config Trunk.toml` from the workspace root; proxies
  `/ws` to `ws://[::1]:8140/ws`.
- A second `cargo run -p livemix` hands over to the first; `--no-single-instance`
  runs two.
- E2E: `cargo test -p e2e` (it builds the frontend itself). Its own runner, so
  `-- --parallel 2`, `-- --headed`, `-- --browser chrome`, `-- --exact`,
  `-- --list` and a name filter all work; `-- --timeout` and `-- --grace`
  bound how long one test may run and how long a stop waits for it
  (see **Browser tests**).
  **Once a change is in, run `-- --last-session` rather than the whole thing** -
  it re-runs only what the last run did not pass; see **Browser tests**. Its
  **library's** unit tests are not in that run and are not in
  `cargo test --workspace` either — `cargo test -p e2e --lib` is the only
  thing that asks for them.
- **The cheapest complete sweep is two commands, not three:**

      cargo test --workspace -j 4 --no-fail-fast && cargo test -p e2e --lib

  `cargo test --workspace` already runs e2e's *integration* target — measured,
  the same 273 tests — so a separate `cargo test -p e2e` after it is a hundred
  seconds and a browser for nothing. Only `--lib` adds coverage.

  **Bound every test command with `timeout`, and keep the `-j 4`.** Dropping
  the throttle and running a bare `cargo test --workspace` hung for fourteen
  minutes with no output: `cli`'s `tests/control.rs` starts a real server per
  test, and under the full parallel load one of them never came back.
  `a_name_nothing_answers_to_is_an_error` was the one sitting there, and it
  passes **in 0.02 seconds when run alone** — so a hang here says nothing about
  the test and everything about what else is running. A run with no deadline
  looks identical to a slow one until somebody notices the clock.

  **`--no-fail-fast` is not optional on a full sweep.** Cargo stops at the
  first failing *target*, so one broken thing hides everything after it: a
  `wasm-opt` crash in the e2e target once left 224 tests run out of 1829, with
  28 of 29 targets never executed — including the one test the sweep had been
  run to verify. Read as "the sweep is red, the new merge is suspect", that is
  the wrong answer twice over: the merge was not implicated, it was simply
  never measured. The cost is a longer run when something is broken; the
  benefit is that an infrastructure failure cannot erase the verification you
  wanted.

- **Two shapes of `SIGSEGV` show up under parallel load**, neither a code
  fault: rustc under `-j`, which `-j 4` gets through, and a rustc stack
  overflow, which `RUST_MIN_STACK=16777216` answers. A third used to: `e2e`'s
  own `trunk build` ran `--release`, and `wasm-opt` on that release wasm
  crashed under memory pressure — seen with swap exhausted (8Gi used, 21Mi
  free) at load 16, with three sessions building concurrently. `e2e::dist`
  dropped `--release` (trunk only runs `wasm-opt` for a release build), which
  is the fix, not a workaround — the suite never needed the optimisation, only
  a working build. `trunk build --release` for an actual release (see below)
  can still hit this; retry it, and hold other builds off for that build
  specifically rather than serialising everything.
- The config database defaults to `<config_dir>/livemix.db`.

`--serve <dir>` serves the frontend from a directory and wins over the embedded
copy. It is a fact about how the process was started: nothing stores it and
`autostart_args` does not repeat it.

### Releasing is installing locally

There is no artefact and no publish step. A release is the three installs:

    trunk build --release && cargo install --path ./crates/livemix --features bundle && cargo install --path crates/cli

**Run it only when the user asks**, which they often will as "release it" after
a milestone rather than as part of finishing an item. The three run as they are
written, from a worktree as from the checkout.

The cli crate's binary is **`livemixctl`**, not `livemix-cli` — the name to
check for if you are confirming an install landed.

## Everything gets a test, and the processing stage most of all

**The user asked for this outright on 2026-09-06.** A change lands with a test
for each behaviour it introduces, and the bar rises with how far the code is
from anything a person can see.

**In `crates/livemix/src/mixer/` it is not enough to unit-test a helper.** The
processing stage is where a fault is silent by construction: nothing on screen
says a cycle summed the wrong buffer, released the wrong note or spun a thread,
and most browser fixtures run `without_audio` and cannot see it. Drive
real cycles through the rig — `mixer/tests.rs` and the `Rig` in
`mixer/testing.rs` — and assert what came out.

**The tests to write are the ones a helper cannot prove.** Not "the flag is
set", but "a note held on a strip that solo took away was released rather than
truncated"; not "the gate returns false", but "the cycle did not visit the pass".
A branch whose interesting case is argued in a doc comment while the tests cover
the easy half is not finished.

**Where a behaviour genuinely cannot be reached, say so and say what would be
needed.** That is a useful answer and it goes on the kanban board; leaving it
uncovered quietly is not. `Setup::internal_audio` exercises the real mixer without hardware,
but cannot prove PipeWire scheduling or native transport. Those need the opt-in
real-daemon probes in `audio/platform/pipewire/probe.rs`. The virtual-instrument
probe needs a daemon, not an audio device or an ALSA sequencer.

## Summarize. Do not explain at length

**The user does not read long explanations, and asked for this outright on
2026-09-06.** Report what changed, what it cost, and anything they have to
decide. Stop there.

- **Lead with the answer**, not the reasoning that reached it.
- **A finding is one or two sentences.** The evidence, the traces and the
  alternatives that were weighed go in `AGENTS.md`, the kanban board, or the
  commit message — all three are read on purpose, by somebody looking for them.
- **A decision they have to make is stated as a decision**, not buried in prose.
- **They will ask if they want more.** Volunteering it costs them the time the
  summary was meant to save.

This applies to what the lead writes back to the user. It does **not** loosen
what a worker reports to the lead, or what goes into the files above: those are
records, and a record that omits its reasoning is worth less than one that keeps
it.

## The lead keeps this file and the kanban board current

**Only the lead writes `AGENTS.md` and the kanban board**, and the obligation
that comes with that is upkeep rather than authorship. The user asked for it
directly on 2026-09-06, after a day in which six branches landed and the list
said nothing about most of them. TODO.md was retired on 2026-09-07
(`542d7598`); the kanban board (`hermes kanban`, board `livemix`) is where open
work lives now.

**Write an item down when it is dispatched, not when it lands.** A worker that
is running owns a card with its name on it. Otherwise what is in flight lives
in the lead's head, and a lead's head is not readable by the user, by the next
lead, or by the worker that has to be told what it already owns.

**Prune a card the moment it is done** - not ticked and kept. What landed is
`git log`, and a board that keeps everything stops being a list of what to do
next. **Close the body, not just the header**: a card whose scoping prose
survives its own completion reads as an open queue and gets redone by somebody.

**Prune against what the commits actually say, not against what you remember
asking for.** The check that catches a stale list is `git log --oneline
origin/main..main` read against the open cards - nothing here is ever pushed,
so that range is exactly what has landed and nobody outside this machine has
seen. Ten commits landed on 2026-09-05 and not one of them touched the list;
it still asked for work that was finished, and the next session started by
re-deriving it.

**A decision belongs here, an open question belongs there.** `AGENTS.md` holds
what has been settled - the rules, the models, the reasons that outlive any one
item. The kanban board holds what is still to do, what is still a question, and
what is the user's to answer. When a worker reports something worth keeping,
decide which of the two it is rather than putting it in whichever is already
open.

**A worker never writes either.** It reports the prose and the lead writes it
in. That is what keeps two sessions from fighting over the same paragraph, and
it is why a worker's report should say what belongs in them rather than
assuming the lead will infer it.

Write cards in plain language: the remaining action, its scope, and any
evidence needed to act safely. Do not retain closed investigations, old worker
status, test totals, or repeated warnings as backlog. Keep unresolved choices
separate from implementation tasks. Useful settled reasons belong here, not in
a permanent "not a work item" section of the board.

Two settled review boundaries remain relevant after pruning the old reports.
The plugin rail takes spare strip height; the fader already has a preferred
height, and changing the flex priorities to favor it was tried and reverted.
The rail is also the effect drop target and alignment space across strip kinds.
Separately, the user chose to leave build performance alone; old timing tables
are not authorization to change build profiles.

## A window's filter lives or dies in StoredWindow

**A `WindowKind` variant carrying an id that the stored form has no field for is
erased on the next render**, not on reload. `LayoutState::set_layout` rebuilds
the live window map from the stored form *as it applies it*, so a round trip
through `StoredWindow::from_window` and `into_window` happens immediately. A
press that retargets a window to something the stored form cannot hold looks
inert: the retarget happens, the round trip undoes it, and nothing anywhere
reports a loss.

That is exactly how `RulesFilter::Device` was dead from the day it was written -
`Port` had a `port` field and `Link` had a `link` field, and the device had
nowhere to be written. Found 2026-09-06 after the user reported that filtering
did nothing.

**`a_window_row_keeps_what_it_is_showing` is the guard, and it only guards the
variants somebody remembered to list.** So when you add a `WindowKind` variant
that carries anything, add it to that test in the same commit - the test is not
exhaustive by construction and the compiler will not tell you.

## Solo listening does not interrupt MIDI

An external synthesizer may receive MIDI on one path and return audio on
another. Soloing the return must not stop the messages producing its sound.
Neither direct event delivery nor bus event merging reads the solo selection;
internal instruments, external notes, pedals and real releases continue normally.

A MIDI-only source has no audio to contribute at a listening tap. To hear its
instrument, select the bus or strip producing audio. Solo does not manufacture
note releases; ordinary mute, unrouting and removal still owe releases for every
note and pedal they stop carrying.

## A ring with two ends can say whether the other one is still there

`Sender::has_reader` counts the `Arc`, and it exists because **a sender whose
receiver has been dropped goes on accepting every byte written into it** - so
nothing about writing says the queue has stopped being drained.

That was the whole of the virtual instrument's dead end, reported by the user
2026-09-06 as a meter that would not move: the reading end is handed out once,
the bridge may drop it without the port moving, and the sender left behind still
worked, so every strike went into a ring nobody held. **Anything handing out a
single reading end has to be able to ask whether it still exists**, and whatever
re-mints has to notify the backend to come and take the new one - the notify is
the mechanism, not a courtesy.

## The reading on a MIDI strip is the last voice message

**And that filter is on the audio thread on purpose.** A desk taking MIDI clock
is sent one several times a block and nobody played any of them, so a reading
that latched whatever arrived last would stand empty through a performance.
`mixer::event_message` reads through `api::MidiMessage`, the same decoder the
traffic window draws its lines with, so the two ends cannot disagree about what
a note is.

**Marking the message is a separate call from marking the velocity.** A note-off
has no velocity to mark and is still the last thing that was played, which is
why a released key reads as off rather than leaving the strip naming a key
nobody is holding.

## A missing row on a strip moves the rows above it, not below

The shipped layout is `Link, Taps, Chain, Switches, Fader, Analyze`, and
**`Chain` is the row that grows** - so a row absent *below* `Switches` is
absorbed by `Chain` growing, which pushes mute and solo **down**. A strip
carrying notes was missing two of them, the readouts inside `Fader` and
`Analyze` itself.

**Measure this by drawing the suspected row anyway and re-reading the rects.**
The arithmetic is not obvious from the markup, and a diagnosis that reasons from
it costs a round: this one was first blamed on the readouts alone, and putting
them back left 38px of the 38px still there.

**Fixed 2026-09-06 by drawing the row.** The analyzer is greyed on a strip
nothing audio reaches rather than dropped, and the two mutes line up.
`a_channel_of_notes_stands_its_rows_where_its_neighbours_do` measures it.

## What a strip offers follows what it is configured to carry

**A control that cannot mean anything is drawn and greyed, not taken away. A
meter band for a signal that is not there is not drawn at all.** Settled by the
user 2026-09-06, asked about a tap-point picker on a lane of notes: *keep all
the options - in case audio is routed through it, but show the ones which do not
apply as disabled and do not display audio meters; vice-versa for midi-only
widgets.*

Two reasons, and the second is the one that is easy to miss. A bus takes
whichever half a source gives it, so what does not apply now applies the moment
a microphone is routed in, and **a control that comes and goes as you re-patch
is harder to find again than one that is pale**. And a strip that drops a row
drops it out of the middle, which stands its mute and its solo out of line with
its neighbours' - see *A missing row on a strip* above.

The house treatment is the routing matrix's: greyed, with a title saying why.
`strip-no-audio` is that reason on a strip. **`Block` drops its `onclick` when
it is unavailable** rather than leaving the stylesheet to swallow the press,
which is what lets `block.unavailable` keep pointer events and be hovered at
all.

`Look::carries` is the axis, and it is what the channel is **configured** to
carry: `Carries::configured(kind, midi_enabled)`, read through `capabilities()`
on a port or a bus. No audio channels and MIDI off is a strip that carries
nothing and greys entire; either half alone leaves it usable. A port and a bus
answer this the same way, since `88417c55` gave a bus the same two fields a port
has in place of the single `Signal` it was made as.

**What reaches a channel is a different answer, and the surface is not drawn
from it.** The desk still works it out - `Processor::refresh_feeds`, out of
routes, chains and negotiated formats - and publishes it into `Port::carries`
and `Bus::carries`, where a window that wants to say what is *arriving* can read
it, and where it decides which passes the engine runs. It does not decide what a
strip offers. A control that comes and goes as sources are patched in and out is
the thing the greying was chosen to avoid, so answering the strip's question
from a live arrival would put back what this rule takes away.

## A meter band is a fact, not a preference

**A strip's meter bands say what its channel is configured to carry and nothing
else.** `audio_meter` is `carries.audio` and `midi_meter` is `carries.events`:
a MIDI band where MIDI is enabled, an audio band where there is an audio layout,
and nothing for anyone to set. A MIDI-enabled channel with nothing arriving
shows an idle band rather than no band.

**`api::MidiMeter` is gone**, with its row, its control and its `Midi` config
field, removed in `88417c55` when meters were made to follow the configured
channel. It was a three-way `Auto | On | Off`, and each of the three stopped
having anything to say once a channel answered for itself: `Auto` already read
what the channel carried, `On` and `Auto` were indistinguishable on a MIDI port,
and `Off` asked for a band to be hidden on a channel that does carry notes. A
stored `midi` row is ignored on read and nothing writes one back.

The preference's own defect is why `Look` still keeps three fields where one
would compute the other two. `Look` once held a single `midi` field, and it
decided the plugin chain, the fader, the switches, the analyzer and
`data-signal` as well as the band - so an ordinary audio channel set to *always*
was drawn as a channel of notes and lost its ability to carry audio. **`carries`
answers what the channel carries; `audio_meter` and `midi_meter` answer only
what is drawn.** Both meter fields currently equal their half of `carries` and
so hold no independent information. **Keep them anyway**: the split is what
fixed that defect, and folding them back into `carries` is how it returns.

**A channel that carries notes keeps its mute and its solo.** It keeps its
fader too, greyed, since 2026-09-06 - silencing a channel and cueing one mean
the same for notes, and a DCA riding it carries both halves. So `switches`
follows `look.fader`, not the note question; gating the pair on the same flag as
the fader threw them away with it.

**The last-played readout is not a meter band and does not follow one.** It
follows `notes_only` - `carries.events` without `carries.audio` - which is also
what sets `data-signal` on the strip.

## A reading you can type into

**Clicking away takes the value; Escape puts it back.** Settled by the user
2026-09-06. A field that can be read commits on blur, and only text the
parameter cannot read at all is restored — because setting three parameters in a
row is an ordinary gesture and silently dropping a number you typed correctly,
because you moved on to the next control, is losing your work with nothing on
screen to say so. Escape is the explicit no, and it always discards.

**Out of range clamps rather than refuses.** A drag past the travel, `End`, a
wheel into the stop and a typed number all land on the end. Making the one
gesture that can express `99` the only one that refuses would be the odd thing
out. *Invalid* is reserved for text the parameter does not read as at all.

**`ValueField` is the house component for this**, and a reading owns its own
presses: since the field opens on the number, a double-click there no longer
resets a plugin parameter — the slider and the parameter's name still do, and
tests hold them. **Two props decide which door a reading has**: handing over
`onpress` says the press already means something else and takes the field off
it, leaving `menu` as the only way in; passing neither leaves the field on the
press, which is what a plugin's reading wants.

**On a mixer strip the door is a right-click, and the reason is worth keeping.**
A single press on the gain readout snaps the fader to unity, so typing cannot
have it. A double-click was tried and withdrawn on 2026-09-06: a double-click
always fires a single click first and nothing at that moment says whether a
second is coming, so the only way to keep the fader still was to hold the snap
back by 400 ms — and **the user's judgement is that snapping to unity has to be
immediate**, which it now is. Typing opens from a context menu on the readout
instead. ContextMenu or Shift+F10 opens that same menu from a focused readout;
Enter and Space retain the immediate unity press. Anchor keyboard menus from
the target readout, not `current_target`: Yew delegates that to its event root.
The plugin panel keeps its single click, because nothing there competes for the
press.

**Nothing on screen says a reading is typeable before you try, and that is
settled.** Answered by the user 2026-09-06 against giving typeable readings a
cue: the desk's standard is non-intrusive, and a mark on every readout is a
thing a person has to learn to ignore. The plate `@include reading` draws means
*a reading*, not *a reading you can type into* - `strip > column > readout`
wears it and is typeable through the context menu, and so does
`input.transport-clock`, which is why the two looking alike is correct rather
than the confusion it was once filed as. **Do not re-file the clock's dressing
as a defect**, and do not add a hover cue without asking again.

## What a port's dialog may honestly offer

Audio layout and MIDI support are independent choices, settled by the user
2026-09-06. Every port can expose zero, one or two audio endpoints and one MIDI
endpoint. The audio layout picker stays available even without an audio source;
a setting that decides what can be connected cannot depend on something already
being connected.

The MIDI switch is `ConfigField::MidiEnabled`, not `Midi`: the latter only
controls the meter preference. An own-device node exposes the audio endpoints;
the MIDI endpoint remains on the mixer node. A stored device preference may stay
on while audio is None, so restoring audio also restores the device.

## At an infinite ratio an expander has no knee

A gate steps, and a step has no arc to round off — all a knee could do is move
the switching point by half its width, which the threshold already says. So
`expander_knee` reads the knee as zero once the ratio is infinite. Both
`expander_out_db` and the optimized unity boundary use that result; otherwise
a stored knee needlessly keeps an open gate on the expensive scalar path.

**The rule lives in the DSP function and not at its callers**, because the
shaper and the transfer plot both go through it, and a rule stated twice is a
plot that will eventually disagree with what you hear. The panel drops the knee
row while the gate is pressed, the way the shifter and the generator drop the
controls their mode does not read.

**The compressor is a different case and keeps its knee at every ratio**: it has
no early return, so its soft-knee arm still applies however high the ratio goes.

## A bus is not a signal kind

A bus holds samples and events side by side. It takes whichever half a source
gives it and hands a destination the half that destination supports. The user's
2026-09-06 channel change extends that independence to mixer ports: each audio
endpoint still negotiates audio, and an optional extra endpoint negotiates MIDI.
One transport endpoint never changes into two formats.

Routing draws the audio endpoints and the MIDI endpoint separately. Internal
sends and direct outs remain one route carrying the supported signals; their
channel map describes the audio fold, while MIDI uses the route's enabled state.
Device connections select a particular endpoint and therefore remain separate.

**And it is what lets a recording lane on a bus take a take of each kind.**
`a_lane_plays_a_take_of_each_kind_in_one_cycle` is
`what_a_bus_merges_is_not_what_it_sums` one layer up.

**A bus has no `signal` of its own to read.** `88417c55` replaced it with the
pair a port already answered: a `Kind`, which may be `None`, and a MIDI flag.
`Signal` remains what a single transport endpoint carries, and the stored
`buses.signal` column is still written as the nearest one-word answer to the
pair, for an older livemix reading the same file. Neither is a gate.

What a bus *may* carry is `BusData::carries` - a `Carries { audio, events }`
seeded from `Carries::configured` and then recomputed on the control plane by
`Processor::refresh_feeds` from what actually reaches the bus: the enabled input
links' source formats, a lane, an armed recording, a plugin tap.

**So the passes ask `carries` and nothing else.** `mix_buses` asks
`carries.audio` and `merge_buses` asks `carries.events`, and a bus that carries
both is visited by both. A bus that carries neither costs each pass what an idle
bus always cost.

**But what a bus carries and which buses the audio pass walks are two questions,
and they part company on a tail.** Unrouting the last source from a bus with a
reverb on it leaves a bus nothing reaches - so it carries nothing and its strip
is right to grey - and seconds of audio still to come out of its chain. Gating
the pass on `carries.audio` alone cut that dead mid-cycle; gating it on
`Chain::is_active` instead would have kept every bus with an equalizer on it
walked for ever, which is the cost the gate exists to avoid. So a plugin
declares a *tail*: how many frames it can still put out once its input goes
silent, worked out in `reconfigure` from the parameters that set it and zero for
anything that only shapes what it is handed. `Chain::tail` sums the enabled
slots, `refresh_feeds` arms `BusData::tail` from it **on the fall of
`carries.audio` and nowhere else** - re-arming it while it runs is the forever
case by another road - and `mix_buses` counts it down by the cycle. The audio
thread reads a `usize`; the question that needed the parameters was answered on
the control plane. `merge_buses` has had the same shape for notes since before
this, in `BusData::sounding`.

Delay-based effects budget their stored audio: a reverb its predelay plus RT60,
an echo its time times the audible repeats, an aligner its offset, and Pitch
and the shifting Voice presets the widest `Shift` window at the current rate.
Voice includes the path a pending swap will adopt as well as the current one;
a second configuration can arrive before the first swap has finished.
`only_a_delay_line_holds_audio_worth_ringing_out` forces a new plugin to make
that choice. Ordinary sample shapers declare no audible tail.

The two nonshifting Voice presets with feedback declare a measured one: how
many passes round the loop it takes to reach `SILENT`, times how long one pass
is. One pass is the flanger's longest delay for the alien, and the group delay
of four all-passes at the bottom of the sweep for the underwater, so both come
off the constants the processing itself uses and a changed sweep range or
feedback gain carries the budget with it. Measured against a full-scale tone,
worst over sweep position, sweep speed and rate, they fall 60 dB in 92 ms and
120 ms, inside the 123 ms and 132 ms they are bounded at. **Neither moves with
the sample rate** - under a millisecond between 8 kHz and 192 kHz - which is
why the budget is worked out in seconds and converted with `tail_frames`. The
tail is asked per voice rather than per plugin, so a swap under way covers the
loop it is leaving as well as the one it is adopting.

`SILENT` is that 60 dB as an amplitude, and it lives in `plugins::mod` because
two plugins now budget against it. **It is shared, so moving it moves the
echo's tail too**, and a longer tail is a bus with nothing routed to it going
on being mixed for that much longer.

**And `Carries` is published.** It rides on `BusUpdatedEvent`. `refresh_feeds`
writes down the buses whose answer *moved* and `audio::control::publish_carries`
hands them over between cycles - from `settle`, and from the PipeWire loop,
because a format negotiated outside a reconcile pass moves the answer too.
**The backend is not told back**: `notify_observers` is `notify` minus the audio
client, or the surface's answer would buy a reconcile pass that could only
arrive at the same one. Nothing recomputes it with `without_audio`, so those
fixtures keep the configured seed. Use the internal-engine browser setup when
testing a signal reaching a bus rather than its seeded presentation.

**The two passes stay separate, and that is the user's instruction rather than
an implementation detail**: a sampled audio sweep and a MIDI propagation are two
distinct processing steps, and neither is to be forced into the other's shape.
`BusData::mix` touches `scratch` and never `events`; `BusData::merge` touches
`events` and never `scratch`; neither is reachable from the other. They are
timed under their own names, which they were not until the same day - all three
event phases had been logging under `deliver_direct`, so `timings` published
their sum.

## A synthesizer converts a kind, and a bus is still the adapter

A synthesizer in a bus chain reads its event merge and adds samples to its audio
sum. The event and audio passes stay separate.

**An input channel's own MIDI endpoint feeds its chain.** So a synthesizer
standing on a MIDI-enabled channel that has an audio width sounds there, and the
channel is a source of its own: it carries audio, meters and fades with nothing
routed into it, exactly as a generator does. `read_inputs` splits the port's
channels at the audio prefix - the prefix is the block the chain works, and the
endpoint behind it is the `Messages` handed to it. The events are in place
already, because the same pass captures and plays them before any chain runs.

This reverses the 2026-09-06 reading that a port's audio width "merely makes an
audio chain available" and that notes had to go to a bus to be heard. The user
reported a synth on a channel producing nothing as a bug on 2026-09-07; routing
to a bus is now one way to do it rather than the only one.

**The two ends are not symmetric.** An input port asks
`Inserts::produces_audio` with whether it has a MIDI endpoint at all, linked or
not, because a strike, a lane or the virtual instrument arrives on that
endpoint - so the carry is honest before anything is patched in. An output port
asks with `false` and its chain is still handed no messages: its event endpoint
is a *destination*, filled after the chain has run, so a synth there would be
rendering the cycle before. An audio width of `None` is the case that stays
silent at both ends, whatever its MIDI endpoint carries, because there is no
audio chain there to sound. `a_synth_carries_an_unrouted_midi_channel` pins all
three.

**A synthesizer declares the input it takes notes on, and that endpoint is the
only way events reach it.** `SignalRole::Midi` and `PluginDescriptor::notes_input`
are what say so; `SYNTH` declares `notes` after its audio input, which is the
layout a port already has - audio first, one event endpoint last. `Chain::process`
hands a slot the host's messages only where that input is joined to the chain,
and `Chain::produces_audio` asks the same question, so a synthesizer taken off
the chain is neither fed nor counted as a source. Before this, notes reached
every slot in a bus chain unconditionally: there was no endpoint, so the matrix
had nothing to draw and nothing anyone could unmake.

**It is `INPUT_KEY`'s index, and role is what tells them apart.** A notes input
sits where a dynamics plugin's detector key sits, so `takes_key` asks the role at
that index rather than counting inputs - counting gave the synthesizer a sidechain
it has no detector for, and the chain would have read its events as a keyed audio
signal and metered them as one.

**A bus always offers the endpoint; a port offers one only where it is itself
MIDI-enabled and has an audio width to sound through.** A bus merges events
from everything sent to it, so it always has some to hand a plugin. A port's
own MIDI channel feeds its own chain the same way (see *An input channel's own
MIDI endpoint feeds its chain*, above), but only where there is an audio width
for that chain to render into - a MIDI-enabled port with no audio width stays
silent whatever reaches it, so drawing the endpoint there would be a route
nothing could ever be delivered through. `chain_lines` asks
`chain_carries_midi`, and a port's audio chain line is voided against a notes
input by the ordinary signal rule wherever that answer is no. A keyboard
crossed straight with a notes input is voided as `routing-void-notes-key`
rather than resolving to a detector key, which is a route that would deliver
nothing. **A MIDI crossing is one endpoint on both sides**: `route_delivery`
reads a plugin's MIDI port at widths `(1, 1)`, since at the strip's audio widths
a bus carrying only events could never latch the switch on.

**The event pass runs before the audio pass, and that ordering is load-bearing.**
`BusData::merge` is split in two. `merge_sources` settles this cycle's merge
before `mix_buses`, because the merge is the block a note-driven plugin renders
from. `deliver_events` keeps its old place after the direct-out deliveries, so
what an output port publishes is in the order it always was - moving it would
swap a bus event against a direct event at the same offset.

**A synthesizer's tail is what its voices are holding, not what its settings
say.** A tail is what a chain still owes from input it has already had, and a
synth's input it has already had is *the notes that are down*: nothing sounding
owes nothing, a chord owes its release the way a reverb owes its RT60. So
`Synth::tail` asks the voice pool, and **floors at one frame** - the note-offs a
falling route generates come from `merge_sources` and only `mix_buses` hands
them to the plugin, so a synth declaring no tail would never see them. Nothing
would be audible, and the voices would stay held: the chord comes back the
moment anything reaches that bus again.

Reducing polyphony narrows where new strikes can land, not which sounding
voices are rendered. Slots outside the new pool release normally and remain
in the render and tail scans until silent; resetting them immediately splices
the waveform, and forgetting them until the pool grows revives old notes.

**A chain must be configurable before it produces audio.** The plugin picker
is available on buses and on ports with an audio width. Gating it on active
audio would make a generator unreachable on an unconnected input and a synth
unreachable on a bus fed only by a keyboard.

**`encoded_settings` sits beside `plugin_settings` in the rig on purpose.**
`plugin_settings` stores every value as an `f64`, and **a parameter whose range
counts reads an `f64` back as no answer and falls to its default** - so a voice
count set that way looks set and behaves unset. `encoded_settings` goes through
the descriptor. Reach for it wherever a test sets a counted parameter.

## The icons and flags are in the tree

Everything livemix draws is in the tree and needs nothing fetched.

- **The SVGs are committed**: `crates/web/icons/` (324 heroicons) and
  `crates/web/flags/` (113 flags), beside the `crates/web/taps/` and
  `crates/web/glyphs/` that were always in the tree. `index.html` copies all
  four the same way.
- **`3rdparty/` is now what is owed**, not what is fetched: each upstream's
  licence verbatim, and `3rdparty/NOTICE` naming the project, the URL, the
  pinned revision and what was taken where. Both sets are MIT.
- **`cargo run -p tools -- download-icons` refreshes them**, and is part of
  `download-all`. It shallow-fetches each pinned revision into a temporary
  directory, writes only what changed, deletes what the rule no longer takes,
  and rewrites `NOTICE` from the same table - so a version bump moves the
  attribution in the same run. Running it twice produces no diff.

**Only the flags a defined language resolves to are vendored**, which is why
there are 113 and not 271. The rule is *every ISO 3166-1 code that
`crates/iso639/data/to-3166.csv` points a language at, plus `un`* - derived, so
adding a mapped country brings its flag in on the next sync. A regional locale
can name a country absent from this mapping; sync does not supply that flag.
Check additions to the shipped locale set explicitly. Do not derive the whole
vendored set from `Locale::ALL` or from the shipped `.ftl` files:
both name exactly one locale today, and `Country::has_flag` is generated *from*
the vendored directory, so a one-flag set would make every future locale resolve
to nothing and never pull its own flag in.

**`Locale::flag()` answers `UN` where a flag is not vendored**, rather than
`None`. Refreshing helps only when the mapping includes that country.
`l10n::tests::an_unvendored_flag_falls_back_to_the_united_nations` checks the
fallback; the shipped-locale test rejects reliance on it. The 2026-09-07 review
found the shipped `en-US` locale, mapping, asset and generated styles consistent.

**Installing does not restart what is running.** A server already up keeps its
old image, so after an install the user is running the old binary against the
newly built frontend until they restart it. Say so when reporting an install;
it is one action they will not think of and the two halves look done.

**Check the running process against the binary by inode, not by start time:**

    stat -L -c '%i %Y' /proc/"$(pgrep -x livemix)"/exe   # the image it is running
    stat    -c '%i %Y' ~/.cargo/bin/livemix              # the image on disk

Same inode means the running process *is* the installed binary, whatever its
start time says.

**The one-command version:**

    ls -l /proc/"$(pgrep -f 'bin/livemix$')"/exe

A process still holding a replaced binary prints `... -> /path/to/livemix
(deleted)`; one that has exec'd the new image prints the path clean. That
distinguishes "stale, needs restarting" from "already current" without needing
anything to compare against.

**`pgrep -x livemix` is not good enough** and will hand you an unreadable
answer: a worker verifying something runs its own instance
(`./target/debug/livemix --no-single-instance --db … --bind localhost:8177`),
so `pgrep` returns two pids and the shell passes both to `ls`. Match on
`bin/livemix$` to mean the installed one, or pick the pid deliberately. A test
instance is not a stray — `--no-single-instance` is what stops it exec'ing into
the user's running mixer — so do not kill it.

**Do not compare start times.** livemix `exec()`s itself in place when a second
launch hands over (`main.rs:248`), so **the pid and start time survive while
the image underneath is replaced** — a process reported as started before the
install can be running the code from after it. That misreading has cost real
time twice: once concluding a restart had not happened when it had, and once
telling the user to restart when they already were on current code. `/proc/pid/exe`
showing no `(deleted)` is the other tell.

Also worth comparing the binary's mtime against the commit you meant to ship,
and saying both timestamps when reporting an install. "Installed" and
"installed the thing you asked for" are different claims.

### A worktree is not the checkout the build expects

This one bites in a worktree and nowhere else, and it fails in a way that looks
like something other than what it is:

- **`./win-build.sh -c` needs pointing at the worktree.** Anything touching
  `mixer::` types needs it before it is called done: the WASAPI backend under
  `crates/livemix/src/audio/platform/windows/` is `cfg(windows)`, so a Linux
  `cargo check --all-targets` cannot see it at all. The default `WIN_MOUNT` is
  `Z:\livemix`, the *main* checkout — so a bare run from a worktree silently
  checks the wrong tree and finishes in under a second, which reads as a pass.
  Pass `WIN_MOUNT='Z:\livemix\.claude\worktrees\<name>'` with its own `WIN_SRC`
  and `WIN_TARGET`.

- **Nothing may resolve the workspace root with `env!("CARGO_MANIFEST_DIR")`.**
  `env!` resolves when the binary is *compiled*, and cargo does not rebuild a
  binary whose sources have not changed — so a path baked in this way is the
  path the crate had when it was last built, which stops being true the moment
  a worktree is renamed. `tools`, `e2e::dist` and `e2e::fetch` all did this and
  all now read the variable at runtime, falling back to a walk up from the
  working directory. Keep it that way.

  Worth knowing because **every failure it caused named something else** - at
  the time, an asset directory reported missing at a path nobody recognised,
  and "is trunk installed?" while trunk was installed and on PATH throughout,
  because the missing thing was the working directory rather than the binary. If an error names a path under a
  directory that no longer exists, suspect a stale compiled-in path — and
  `env!("OUT_DIR")` inside `include!` is a different thing entirely and is
  correct.

And one that looks like a stale number and is not:

- **`an_empty_database_takes_only_the_base_schema` counts every column on the
  strip tables.** The count is the *point* of that test, so a column added
  there is a deliberate edit to it and not a number to bump.

## Browser tests

The attention regressions accept `E2E_MOTION=normal` or `E2E_MOTION=reduce`
with Firefox. This sets the browser's actual media preference; tests pause its
native animations at known phases to measure visibility without timing sleeps.
Learning outlines remain visible throughout their pulse, focused faders retain
their outline, and the toolbar solo label stays opaque. Reduced motion keeps
these state indicators steady.

`crates/e2e` drives a real Firefox through geckodriver; everything about
running it is written down in this section.

### Run it incrementally, which is how it is meant to be run

**One e2e runner per project, across all its worktrees.** The runner holds
`livemix-e2e.lock` in Git's common directory before reading a saved session,
provisioning a driver or building the frontend, until browsers are closed and
the report is saved. A competing runner waits and says where. This prevents
worktrees from starting competing Trunk builds; `--parallel` still controls
browsers inside the one run. `--list` does not wait. Independent Cargo/Trunk
commands and old runner binaries do not participate in this lock.

The file stays in place: the OS owns the lock and releases it when the process
exits, including a crash. Deleting the file while another runner waits would
let a third runner lock a different inode and defeat the exclusion. Startup
and cleanup deadlines remain safeguards for a hung browser, not a substitute
for this project-wide exclusion.

**Every run writes down what passed and what did not, and `--last-session`
re-runs only what is left.** This is the way to run the suite once a change is
in: the whole thing is about four minutes, and a fix usually wants the six tests
it broke rather than all 273.

```text
cargo test -p e2e                          # everything, and write a session
cargo test -p e2e -- --last-session        # only what the last run left
cargo test -p e2e -- --session <name>      # only what that run left
cargo test -p e2e -- --last-session --list # what it would run
E2E_SHOTS=1 cargo test -p e2e -- faders::  # and keep what it saw
```

**`E2E_SHOTS` is a directory, and it reads like a flag**, so a relative one is
taken under `target/e2e-shots`. `E2E_SHOTS=1` is what a hand types when it means
*yes*; before that resolution it made a directory called `1` in the test
process's working directory, which is `crates/e2e` — screenshots in the checkout
waiting for somebody's `git add -A`. A snapshot is only written where the
variable is set, so a `driver.snapshot(...)` is left in a test rather than added
and removed.

A run is named after the moment it started - `20260903-131118-open-gate-7c4b` -
so `ls target/e2e-sessions` is in the order the runs happened and the newest is
last. The record is one JSON file per run, written with musli, holding every
test the run *chose* and how it ended.

**What `--last-session` picks up is everything that did not pass**, which is the
failures and anything the run never reached. That distinction is the point:

- **Ctrl-C stops the run properly.** It stops handing out tests, lets the ones
  already running finish — each is given `--grace`, 30s, and whatever it answers
  in that window counts — then closes the browsers, writes the session, and
  exits non-zero. Whatever was still queued is recorded as *not run* rather than
  lost, so `--last-session` carries on where you stopped instead of starting
  again, and a test still running when the grace is up is dropped the same way:
  *not run*, not a failure it did not earn.
- **One test cannot hold the run open.** A test has `--timeout`, 30s by default,
  to answer in; past that the suite fails it naming `--timeout` and moves on,
  and `--timeout 0` waits for ever. A test here waits on observations that each
  carry a deadline of their own, so one running this long is stuck rather than
  slow — and a stuck one should not keep a browser away from the tests behind
  it.
- **An interrupted run is not a pass**, however many tests passed inside it. The
  exit code says so and the session says so, because a suite that reports green
  on a run that stopped early is the erosion this file exists to catch.

Filters still apply, so `--last-session mixer::` is what is left of the mixer
tests. A run picking up a session writes a session of its own, so fix, re-run,
fix again narrows each time.
The runner prints the `--last-session` command itself when a run leaves
something behind.

**Two things about the rig that each cost a full browser cycle to learn**, both
found writing `matrix.rs` and both invisible from the source:

- **Everything the `graph` fixture publishes is MIDI** — one bridge, every port
  `8 bit raw midi`. A device crossed against the *default* audio ports answers
  `routing-void-signal`, because the signal rule is read before the machine's
  own pairings, so a test wired that way finds no link crossing to press at all.
  Make MIDI ports (the add button's context menu, `add-signal-midi`) and a MIDI
  bus, or there is nothing on the grid to test.
- **Synthetic graph fixtures cannot establish native links.** With
  `.without_audio()`, assert their offered crossings and stored rules, not a
  PipeWire connection. Internal-device tests are different: use the internal
  engine and assert that a played note reaches the destination meter.

**A key rename does not need a browser to be checked.** `l10n.rs` has two tests
that close over each other — `every_key_the_code_asks_for_exists` and
`every_key_is_one_something_asks_for`. Because they check both directions, a
half-finished rename fails one of them: a key the code still asks for and the
catalogue no longer has, or a key left in the catalogue that nothing asks for.
`cargo test -p web` runs them in about two seconds and needs no wasm target and
no `trunk` — which makes it the gate to reach for on renaming and relabelling
work, ahead of anything that starts Firefox.

## Browser fixtures and real internal processing

The default browser setup uses `.without_audio()`: no processing loop replaces
the nominal `Carries::of(signal)` seed. It can test presentation, not changing
signal presence or delivery. Keep those fixtures deterministic; do not make a
meter assertion pass by seeding a meter value.

`Setup::internal_audio` instead runs `Application::with_internal_audio()`. The
Null backend reconciles the desk and advances the production mixer, injection
queue and meters without platform devices. This mode stays pinned across backend
settings changes and server restarts. The session retains that runtime choice,
not its one-shot graph or controller fixtures. Use it for Keyboard-to-input-meter
tests and other internal signal transitions; native transport still needs its
own backend test.

`keyboard::virtual_instrument_reaches_a_regular_input_without_hardware` creates
an ordinary input through the UI, chooses audio None and MIDI on, connects the
Virtual Instrument in Routing, and observes the real meter while holding mouse
and typing keys. It also checks note-off, decay and distinct notes after a server
restart without recreating the route. It and the older input-routing regression
passed on Chromium on 2026-09-07. Firefox crashed in its graphics process before
returning a test result; that run is not a pass.

**Two greyings that look alike and are not.** `!audio` used to mean *this is a
channel of notes*; since `bb82db14` it also means *nothing reaches this yet*, and
code that conflated them drew a MIDI voice readout on an unassigned DCA. Reach
for `notes_only` (`carries.events && !audio`) where the question is really "is
this a channel of notes". And split a setting from a measurement: a **level**
greys with its fader, a **peak** greys wherever there is no signal to measure.

## The browser suite cannot see an ordering bug

**`crates/e2e` runs the desk on a `new_current_thread` runtime** (`harness.rs`),
where spawned tasks are polled in the order they were spawned. The shipped
server is `new_multi_thread` (`livemix/src/main.rs`), where a spawn from a
worker goes into a LIFO slot and the *later* spawn is polled first.

And **a connection's requests are one task each, in no order anyone promised**:
`musli_web`'s `handle_request` does `set.spawn(..)` per request. Two requests
sent back to back in one browser task - an edit and the question that follows it
- therefore arrive in order and are *applied* in either. On the harness the edit
always wins; in production it usually loses.

That is how a take kept its old waveform through a resize (`b2094622`): the
peaks request read the take's placement before the resize beside it had been
applied. Three fixes were written and validated against a suite that could not
exhibit it.

- **Do not trust the browser suite about anything ordering-shaped.** It is
  evidence about markup and about arithmetic, not about concurrency.
- **A request that reads mutable desk state is a request that may read it from
  before the edit it followed.** Put what the answer is *about* into the
  question, as `api::SnippetPeaksRequest` carries the stretch it wants drawn.
  Then the answer cannot be about a moment.
- Factoring a handler arm into a plain `async fn` is what lets a test state this
  without needing the race; see `web::snippet_peaks` and its test.

## A tolerance wider than the fault is a test that cannot fail

The waveform shortfall (`78944c15`) survived two rounds of "covered and not
reproduced" because every gate aimed at it was blunter than the thing it was
aimed at:

- The browser helper asked that the columns a drawing *has* carry audio, and
  justified skipping the rest with a claim that is false -- that a take whose
  summary covers half of it draws the other half at the mid-line. It draws
  *fewer columns*, and the rest of the take has no points at all.
- Once that was fixed, its tolerance was a column and a half. The fault is one
  bucket, which is about one column. Both readings passed.
- The one server test aimed at the same arithmetic passed `to = usize::MAX`,
  which turns the clamp off -- so it could not reach the line that was wrong.

**Before believing a test covers something, work out how large the fault would
be and compare it against the slack.** And pass the values a caller actually
sends: a sentinel that disables the branch under test is not coverage of it.

## Testing a path that has a fallback

**On any path with a fallback, a test that asserts the work got done cannot
tell the fast path from the slow one, and will pass against an implementation
that does nothing.** livemix is full of these: signal falls back to the control
socket the moment datagrams stop, a link that loses its fast path keeps
carrying, a stream that cannot be read is dropped rather than answered. In
every one of those, "the thing arrived" is true whether or not the code under
test works at all.

So assert the *mechanism*, not the outcome — that a datagram arrived after the
move, not that a run arrived. `Engine::datagram_last` exists for exactly this.

And **verify the test fails against the old code**, by reverting the fix and
watching it go red. Do it faithfully: a partial revert that leaves the new
comparison in place is a different implementation again, and a test that passes
against *that* has told you nothing either. Only the original form, restored
exactly, proves the test can fail. This has caught a worthless test twice —
once where the assertion could not distinguish the paths, and once where the
revert was not a revert.

## Measure before you fix, when the fix is large

**A chain of true premises can still end in a false conclusion, and re-reading
will not find it.** MIDI input was diagnosed as a UMP encoding problem on five
premises that were each verifiable and each correct: the SPA header deprecates
`SPA_CONTROL_Midi`, PipeWire's source has a UMP path, `state->ump` is probed
from ALSA, the daemon here is 1.6.8, and a test in the tree asserted a UMP
packet says nothing. The conclusion was wrong. This machine sends legacy MIDI
1.0, and the real fault was a trait method with a default no-op body.

One `tracing::debug!` in `Ear::hear` settled it in a minute:
`heard kind=2`. Without it, a correct UMP decoder would have been written for a
problem nobody had, and the actual bug — one line — would still be there.

So when a diagnosis implies a large piece of work, **spend the minute that
distinguishes it from its neighbours first.** The cost of the measurement is
always smaller than the cost of the work it authorises, and reasoning is at its
most convincing exactly when every step of it is sound.

## A diagnostic that says nothing

**Check the diagnostic before theorising about the silence.** Seventeen help
tests once died on a wasm trap with no panic message, and the chase spent a
stack-size experiment, breadcrumb instrumentation, two wrong leads and an
authorised debug-symbol build. **The answer was in the stack trace the whole
time**, behind a `.slice(0, 300)` in the diagnostic itself that cut it after two
frames. Widening it named the fault outright.

The cause was two `use_effect_with` calls registered *below* an early return, so
a render that took the return registered fewer hooks than one that did not. The
X button survived it and Done did not, because Done writes a config and gets
three consecutive re-renders where the X gets one.

Two corollaries worth keeping. **Hoisting hooks is not enough on its own** - the
first attempt added them above the return and left the originals below, giving
four effects and a failure identical to the bug, which would have read as "the
diagnosis was wrong". And **the panic ban could never have caught this**: the
panic is inside Yew, and the ban scans our own source for panicking calls. That
is a precise limit on what it guarantees.

The same lesson applied within the hour to `wait_texts`, which reported what it
expected and never what it read, so an empty list and a wrong name failed
identically. It says `last read [...]` now.

## A test that passes alone and fails in company

**Not automatically the test's fault.** The reflex is "flaky, or pollution",
and it can be wrong in a way that hides a real bug: what ran before may have
put the system into the state where the bug lives, so the test was not polluted
by its company, it was *completed* by it. Found this way once already — a UDP
banner test passed alone and failed after another test that left the host
pinned, which was the one state in which giving a pinned address up was broken.

**The distinguishing question is whether the state the earlier test leaves is
realistic.** A pinned host is somewhere a real machine gets to, so a test
finding a bug there found a real bug. A leftover temp file or a mutated global
that no deployment produces is pollution, and should be cleaned up rather than
depended on. Genuine order-dependence exists and a suite whose tests rely on
each other's leavings is worse than one whose tests do not.

Either way the fix is the same: **have the test reach that state itself**, so
the coverage is kept and the dependence on ordering is not.

A full sweep is the only place tests meet each other. A worker running one
filter sees its test in an empty world.

## Lessons a suite taught, kept because each cost a round

The work that produced these is `git log`'s to record; what outlived it is the
rule.

- **A pointer capture eats the click and the double-click that follow it.**
  Adding a draw gesture to the piano roll on 2026-09-05 cost most of a session
  to this: an `ondblclick` on the take never fired at all. `TakePresses::press`
  calls `set_pointer_capture` on the lanes, and the browser then delivers every
  click and double-click after it to the **capture element**, not to whatever
  the pointer is over - so the handler was on an element that could no longer
  receive the event, and the event's own `target` answers a question nobody
  asked. The probe that settled it in one run was an unconditional edit at the
  top of the handler, which added nothing and so proved the handler was never
  reached. The gesture now hangs off the lanes' own `<section>` and reads what
  the pointer is on back with `document.elementFromPoint`. `seam.rs` had looked
  like a counter-example and is not: there the capture element and the
  `ondblclick` element are the same one.
- **Anchor a splice on text that appears once, or check which match you got.**
  `96e7d2a6` shipped a defect every gate passed: a stylesheet rule spliced in on
  `.matrix-open {`, whose first match was a *nested* rule, so the `>` in front of
  it bound to the new selector and the rule landed scoped to one axis. Sass
  accepted it; `fmt`, `cargo test -p web` and the e2e all passed, because
  nothing gates what a stylesheet means. Fixed at `fbbfc462`. This is the reason
  source is edited with the editing tools rather than with a script.
- **A helper that stands in for the loop must be suspected of standing in for
  the bug.** `testing::settle_learn` called `close_midi_learn_window` directly,
  so the suite tested the *decision* and never crossed the delivery - and the one
  broken link was precisely the link no test touched. Harder to see than "a test
  that turns off the thing it is aimed at", because nothing was switched off:
  the helper simply stood where the application loop should have been. Where a
  decision is deferred to a timer, something has to arm that timer, and a test
  that fires it by hand asserts nothing about who was supposed to.
- **A test that turns off the thing it is aimed at cannot reach it.**
  `a_window_carries_audio_across_the_whole_take` passes `to = usize::MAX`, which
  disables the very clamp that was wrong.
- **A selector that matches nothing makes every check under it pass vacuously.**
  The monitor's browser test was green-by-accident twice this way: once because
  an open menu's backdrop swallowed the press meant for the next one
  (`driver.close_menu()` exists for this), and once because the line ellipsis is
  drawn on the run's actions, not inside `routing-line`. A count that can only
  ever be zero proves nothing - assert the positive case in the same test.
- **`find_all` answers in document order and takes are held by random
  identifier**, so "the second take" is a coin toss. Pick a take by where it is
  drawn (`rightmost`).
- **A rule says what *should* be wired and outlives the device it names.** Ask
  the graph what is wired, through the same call the matrix draws its ticks
  with; that is what `routing::heard_on` does and what the first, withdrawn
  attempt at it did not.
- **Three ways an audit of those zero-only assertions lies to you**, each of
  which cost a round when twenty-six of them were gone through. **Containing a
  string is not being able to render it** - two selectors are emitted by a match
  arm whose only caller filters that kind out, and a `data-test` audit asking
  "does this literal appear" cannot see an unreachable path. **A message key and
  a `data-test` are spelled alike**, which is how one selector naming an l10n
  key and no element at all survived a reading pass. And **a mechanical audit
  cannot see a pairing written on a neighbouring selector** - four of eleven
  "zero-only" names are honest absence checks whose positive half is asserted
  three lines away on a different selector. That is the one thing a script gets
  wrong and a reader gets right.
- **A state a browser cannot reach can be seeded.** The retired-takes rows need
  a set-aside take, which follows recording and so cannot be made through the
  browser at all. `livemix::testing::seeded` writes to the in-memory take
  storage before the desk reads it, and is the general answer whenever a browser
  test needs a state the browser cannot produce. **A fixture that is only ever
  counted will be nonsense**: that same take was seeded as 64 zero bytes once,
  which passed every test that counted rows and failed the first one that read
  the file.

## Cancelling a task is asking, not telling

`JoinHandle::abort` requests cancellation; it does not wait for it. Anything the
task holds — a bound socket above all — comes back when the task actually
stops, not when `abort` returns. Binding a replacement into that gap is a race,
and it looks like the resource being spuriously unavailable. Await the handle
when what it holds is what you are about to take.

## What livemix holds in memory

Almost everything is bounded by the model. The exceptions:

- **The audio thread's buffers keep their capacity on purpose.** Control-plane
  passes (`refresh_tracks`, `mixer::Taps`, `Keys`, port channel lists)
  `clear()` and refill. A shrink-to-fit would hand the next cycle an allocator.
- **Bounded by construction**: undo (`UNDO_DEPTH`), the timings cache (an hour of
  1s windows, each carrying a `DeviceWindow` per open endpoint — a handful, so
  the hour is under a megabyte), the log's tail (`logging::KEEP_LINES`, about
  half a megabyte at worst), the error sink, every model map.
- **A take being written is bounded by decimation**: past
  `file::LIVE_MAX_BUCKETS` the finest level is halved in place and its bucket
  doubled, holding any take to about sixteen megabytes of stereo.
- **An export is not bounded, and that is known.** `tracks::export` renders each
  lane to a WAV in memory; bounding it means streaming the response.

## The cache

`cache` is `key TEXT, value ANY`, and it is **not** configuration: nothing in it
was chosen, so losing the table costs a restart its history and nothing else.
Hence no `json_valid` check and nothing seeded, where `config` has both. Keys are
the same closed `api::ConfigField` set (`ConfigField::CACHE`); an unknown key is
skipped at load.

`timings` is an hour of one-second DSP windows in `musli::storage` (positional,
because only this build reads it), written once on the way out and read once at
startup; an undecodable payload is logged and dropped — which is also what a
window that has since grown a field costs, and the whole of what it costs.

**A window is stored as its accumulators — `sum`, `sum_squares`, `count`, `min`,
`max` — never as an average**, which is what lets the DSP chart zoom: adjacent
windows merge exactly (`api::TimingSample::merge`). The health counters are in it
on the same terms, as **deltas** rather than totals, because a total is the one
form that cannot be drawn against time: every column would be at least as tall as
the one before it. `api::TimingSample::devices` is that said per endpoint for a
backend that opens its own (`api::DeviceWindow`, matched by name across a merge
so an endpoint that came or went inside a merged stretch keeps its own troubles);
it is empty on PipeWire, which has one clock for the whole of itself.
`history` (undo) sits beside it.

## Migrations

**The base schema is always complete.** `0000-00-00-00-initial.sql` spells out
what livemix stores *now*, not what it stored at the start, because
`db::do_migrations` picks between two routes:

- **An empty database** (no user table — asked before the bookkeeping table
  exists, so the question is not circular) is built by the base schema alone, and
  every later migration is *recorded without being run*.
- **A database that already holds a schema** runs every embedded migration not
  yet recorded, in filename order.

So a schema change is **two edits**: `0000-00-00-00-initial.sql` in place, and a
new dated migration carrying the same change. They must agree, and the two are
never both applied to one database.

The directory holds the base schema plus whichever dated migrations have not run
everywhere yet; older ones are removed. `do_migrations` walks what is embedded,
never what is recorded. `db.rs` has a test that a fresh open succeeds and
produces the complete schema.


# Working notes carried over from CLAUDE.md

Written in a session that did not know this file existed, so read the overlap
against what is above rather than beside it. **One claim in it was wrong and is
not reproduced here**: it said livemix publishes exactly one node, and concluded
that MIDI could never have a quantum of its own. See "Ports that are their own
nodes" above, which had it right the whole time -- `Bridge::open_device` stands
a port on a `client-node` of its own, and what refuses that to a MIDI port is a
media-class policy rather than the architecture.

A live mixing desk: a PipeWire client that draws itself in a browser.

**This file is where a decision is written down**; the kanban board (`hermes
kanban`, board `livemix`) is what is still to be done, still a question, or
still the user's to settle. Read this one for why something is the way it is,
and the board for what to pick up.

## Moving a worktree, and how git lies while you do

Moved here from the team skill on 2026-09-02, when that file was cut back to
role definitions. None of this is recoverable by reasoning; all of it cost time
to find.

**`git worktree move` and `git worktree remove` both work.** Use them. They
refused for years on a tree with populated submodules, and a six-step manual
recipe lived here because of that; there are no submodules any more, and both
commands were retested on 2026-09-06 - move, `git status` inside the moved tree,
then remove, all plain and all fine.

**Never move one while anything is running in it.** A rename under a test run
kills it and takes down any other session whose cwd is inside. A build in flight
dies even though `mv` preserves the inode: `trunk build` lost its output
directory mid-build. Treat any test result straddling a move as *unrun*, not red.
**Untracked files do not move** in the sense that matters - a session still
writing to the old absolute path recreates it as a husk holding exactly the
uncommitted work. Check `.claude/worktrees/` for husks afterwards and diff before
deleting.

**A session whose worktree moved under it may or may not survive, and a wedged
one can recover itself in three steps** - the middle one is the one nobody
guesses:

1. `ExitWorktree(action: "keep")` - clears the stale pin, drops you in the
   launch directory.
2. `cd` into the repo, but **not** into the target worktree.
3. `EnterWorktree(path: "<target>")` - now succeeds.

Step 2 is needed because the two refusals push opposite ways: from the home
directory `EnterWorktree` says "not in a git repository", and from inside the
target it says "is the current working directory". Only a third location
satisfies both. Step 1 alone strands the session, which is what made this look
unrecoverable and cost a worker most of an afternoon.

### Git lies while a worktree is being moved

The worst of it, because every false answer points the same alarming way. Run
from a worktree mid-move, git does not fail - it silently reports a **clean
tree** with new files sitting there; **refuses `git add`** as ignored, naming
`.claude`; reports **zero files** for `git ls-files` on a directory full of
tracked ones; says a tracked file is **not tracked**; and shows **no `.gitignore`**
at the worktree root.

The cause: git loses the worktree root mid-move, walks up, finds the *main
checkout's* `.gitignore`, and matches its `/.claude` rule against the worktree's
own path - because these worktrees live under `.claude/`. **Every worktree here
is one directory-move away from appearing wholly ignored.**

This nearly produced a false P0: the signals together read as "a commit
references a `mod` whose file was never committed, so main is unbuildable". What
killed it was `git show --stat <sha>` showing the file at +194 lines,
contradicting the rest. Main was fine. **If a worktree suddenly reports
everything ignored or untracked, check whether it is mid-move before believing
any of it** - and prefer `git show` or a query from a healthy worktree as the
tie-breaker, since those read the object database rather than the working tree.

## Merging a worker's branch

Also moved from the team skill. `git merge --ff-only <branch>`, always - it
refuses rather than inventing a merge commit when the situation is not what you
thought. Never force, never rewrite, never push. Verify rather than trusting a
report: the branch exists, the tree is clean, and `git merge-base --is-ancestor
main <branch>`.

**A clean rebase is not a correct one, and an exhaustive `match` is where this
bites.** On 2026-09-06 a rebase silently auto-merged
`only_a_delay_line_holds_audio_worth_ringing_out` by taking the worker's older
copy of the region over `main`'s newer one - no conflict raised, and a landed fix
reverted. It surfaced only because the test then failed. A long `match` whose
arms two branches both edit is a magnet for this: the regions do not overlap
line-for-line, so git merges them happily and the *set* of arms comes out wrong.
**After a rebase, read what you have in any such region rather than trusting a
clean result, and re-run the tests even where nothing conflicted.**

**Re-run the targeted tests on `main` after every merge, not on the branch.** The
same day, `961b98bf` had to fix a guard that failed on `main` and on neither
branch: one branch wrote an exhaustive `match` pinning which plugins hold a tail,
another gave `Pitch` one, and neither could see the other. That is what the
re-run is for, and it is the only thing that finds it.

**`--ff-only` takes exactly one sibling.** Branches cut from the same base are
siblings, not a chain: the moment one lands, every other stops being a
fast-forward. A batch of N costs N-1 serialised rebases - invisible while there
is always an author awake to rebase, and fatal to the last branch the moment its
author stands down. That has happened here, stranding a fully gated branch.
`git merge-tree --write-tree <a> <b>` answers "will these two conflict" without
touching the working tree, and is worth running before the queue matters.

**A branch whose content was cherry-picked is still unmerged, and may be a
trap.** It reads as N-ahead because its own commits never landed, but merging it
would reapply whatever the cherry-pick deliberately dropped. Check *content*
against main, not the ahead count, and prefer deleting the branch once its
content has landed.

**`git cherry` says which of those commits are already in main.** A `-` from
`git cherry main <branch>` is a patch-id identical to one that landed, however
different the hash, and `git rebase main` in the worktree drops them by itself:
what survives the rebase is the branch's genuinely new work on top of main, and
`--ff-only` then lands it with no merge commit. The rebase also does the sorting
the ahead count cannot. A commit may come back **empty**, because main's version
of the same change grew past the branch's - skip it, after reading its diff to
be sure nothing is lost. A commit may **conflict**, because main restructured
code the branch touches - keep main's structure and re-apply the branch's intent
to the new shape, which is what the mixer's regrouped `given_over` wanted when
the icon element sweep landed.

**The check no sweep can perform: a change that removes a check.** A deleted
assertion, a weakened rig, an added `#[ignore]`, a removed `data-test` all sweep
**green**, precisely because they removed what would have gone red. So when a
diff deletes lines from a test file or a rig, the author writes a sentence
saying why before it lands. This is not hypothetical: a settings-layout branch
was twenty minutes from silently reverting the test rig that was the day's only
defence against a bug that had cost the day. The cheapest guard is five seconds
- `git diff --stat main...HEAD` and read the *file list*; a file nobody meant to
touch is the tell.

## Comments, and why there are few of them

On 2026-08-31 roughly 23,000 lines of comment were removed from `api`, `web`,
`livemix`, `e2e` and the small crates. The instruction was to be aggressive: the
codebase had grown a dense, bolded, multi-paragraph style that mostly restated
what the code beside it already said, and reading it cost more than it returned.

**Do not restore that style, and do not pattern-match on what survives.** A few
long blocks are still there because they carry a doctest or an ASCII diagram,
and they are the exception. If you find yourself about to write three paragraphs
above a `let`, write nothing instead.

Exempt crates, left untouched because they may be published one day: `pod`,
`pod-macros`, `client`, `protocol`, `zerocopy` and `system` are the PipeWire
stack, and `midi`, `dsp` and `realtime` are reusable libraries. Ask before
trimming any of them.

`crates/web/style` went the same way on the same day: 5,633 lines out of 39
files, leaving the public-domain attribution at the top of `_reset.scss` and
nothing else. A stylesheet is the one place where a rule can be correct and look
wrong, so a note is allowed where a later reader would otherwise "fix" it - the
compositing group on `.rotary-dial::before` and the `height: auto` that stops
`range-strip.round` being over-constrained are the shape of it. Those are rare.
Everything that merely restated a declaration is gone.

The test a comment has to pass: it records a decision somebody would otherwise
re-litigate, or it points at a test. A comment that describes mechanics fails it
and should not be written.

## Read a comment as a claim, not as a finding

What comments survive say **why**, not what, which is what makes them worth
reading at all. It is also the one thing to be careful of: **seven of them
turned out to be confidently wrong in a single day**, and each one had stopped
somebody looking.

- `ControlStrip` said an internally tagged enum "does not read back" through
  `musli::value`. It does. The shape chosen to dodge that non-existent problem
  is what lost **every MIDI mapping anybody had ever made**.
- `deliver_controllers` said the cycle drains "one wakeup later". It drains in the
  same loop iteration, microseconds later.
- `value_from_json` said a value written by one and read by the other is the
  same value. Not for enum variants carrying a payload.
- A `line-meter .midi` stylesheet rule was written against a class nothing could
  ever set, and had been dead since it was written.

A comment saying what code *does* is falsified by reading the code beside it. A
comment saying **why** survives being wrong indefinitely, because checking it
means reconstructing an argument rather than reading a line. **Prefer a comment
that points at a test.**

**Three more in one day, 2026-08-29, and what they had in common is the point.**
Each described something that would have mattered *if it were true*, which is
exactly the kind of claim a reader builds on rather than re-derives:

- `_matrix.scss` called three live rules the patchbay's. The patchbay had been
  folded in; one of those rules had already been orphaned, noticed and revived
  once, so a second reader deleting it on the strength of the word would have
  undone that.
- `every_line_of_the_matrix_carries_an_ellipsis` claimed one press per line. It
  was passing, and passing for a reason its own comment denied: the menu is
  drawn once per distinct *end*, and only that fixture's four mono ports made
  the two counts agree.
- `config.rs` said "Redrawn from the config listener like everything else here."
  There was no config listener. Turning a controller's motors on did not show
  its port, and no test said so until one was written.

**None of the three could fail a gate**, and the middle one is the sharpest: a
green test whose comment was wrong about why it was green. So read a comment's
claim as a lead, not a fact - and when the answer decides what you do, the
cheap move
is to grep for the thing it names before believing it.

### A conflict-free rebase is not evidence that it compiles

Two workers rebased onto each other's landed work on 2026-08-29 and one of the
merges was textually clean and **did not build**: each had added an identical
`const TO_DEVICES` to `crates/e2e/tests/e2e/routing.rs`, in different parts of
the file. Git reconciled both happily — there was nothing to conflict, since
neither had touched the other's lines — and rustc rejected it as E0428,
redefined in the value namespace.

What makes this worth writing down is where it hides. Conflict markers cannot
show it. Neither can `cargo test -p web`, which was **green in the same run**:
the workspace crate compiled, and only the e2e binary broke. So the two cheapest
gates both pass.

**It is likeliest exactly where two people worked from one brief**, because they
reach for the same name for the same thing. So after any rebase across another
worker's branch, build the target that actually contains the shared file before
reporting ready — for a test-file collision that means the e2e binary, not the
crate under test.

**And note where the check has to live: nowhere on either branch.** The author
of each constant ran the e2e filtered to its own test and it compiled and
passed, because on that branch there was only one of them. No gate either worker
could have added would have surfaced it. Only compiling the two together does,
which makes this structurally the integrator's to catch rather than an omission
by whoever wrote it.

### Two habits that separate a green run from evidence

Both come from the same observation: a suite reports on the checks it contains
and on the code as it stands, so neither says anything about whether a new check
is worth having.

- **Prove a new test discriminates.** Break the behaviour it claims to pin,
  watch that exact assertion fail, then revert — and verify the revert by diff
  *and* re-run, rather than assuming the revert was clean. A test never seen to
  fail is one whose discriminating power is unmeasured. Cost: one extra run.
- **Re-run before re-diagnosing.** A list of failures describes the tree it was
  taken from. One carried here for a day named 24; when the suite was finally
  asked again, 21 had been fixed by commits that landed after the run which
  recorded them and nobody had asked since. **A stale failure list reads exactly
  like a live one**, so the run that produced it is part of the finding.
- **A failing assertion is not evidence the assertion is wrong.** Three fader
  tests failed and each turned out to have been *correctly* calibrated to a
  1000-wide table that had since moved to 1200. Work out what the code now
  yields, and why, before touching either side. One of the three was a literal
  `999` meaning "one step off the top", true only while the table was 1000 wide;
  it reads `api::fader::FADER_MAX - 1` now and cannot go stale again.
- **Run the neighbours, not only the new test.** Ask which existing test is most
  exposed to the change and run that one deliberately. Twice on 2026-08-29 this
  turned "it passes" into "it passes *for this reason*" — a filter test survived
  a signal change because it toggles devices back on first, and a control-port
  test survived controllers leaving the columns because the control *row* stays
  on `From`. Both reasons would otherwise have been reconstructed by whoever hit
  them next.

### Nothing gates what a stylesheet means

Sass compiles, `cargo test -p web` passes and the e2e suite passes whether or
not a rule matches anything. Two shapes of silent failure have each cost a
round, and both look like the feature was never written:

- **A `:has()` that reaches for a descendant which has moved.** `ContextMenu`
  draws through a portal (`ui::context_menu`), so a menu is not a descendant of
  the `<strip>` that opened it. `strip:has(block.shown.hidden)` had therefore
  been fading nothing since the eye moved into the menu, and had no test because
  the test asserted the eye's own class instead. The fix is the same one every
  time: put the state on the thing it belongs to (`strip.hidden`) and assert
  *that*, rather than inferring it from a descendant that can move away. Three
  dead `:has()` rules have been found this way now.
- **An icon alone inside `.form-toggle` collapses.** That class is built for a
  form: it carries a word and divides the row it stands in. The `icon` element is
  `height: 100%` with `aspect-ratio: 1`, so it takes its size *from* the button
  and gives none back — the button shrinks to its padding and the glyph paints
  outside it, far enough that geckodriver reports neighbouring presses as
  intercepted. Give the glyph a height of its own and `aspect-ratio` turns it
  into a width, which is what `.menu-glyph` already does.

**Both directions are gated.** `crates/web/src/classes.rs` asserts that every class
the markup writes statically has a rule, a generated name, or an allowance entry
carrying a written reason behind it, so a class name that never lands anywhere
goes red in `cargo test -p web`. It is built the way `l10n.rs`'s key audit
already was, and it reads `then_some` as well as whole string literals, which is
how nearly every conditional class in this tree is written.

The reverse check also requires class context. A tooltip saying “click to cycle”
once kept an unwritten `.cycle` rule alive because every quoted word counted.
Local bindings now follow token groups and lexical scope, including tuple
positions: a tooltip beside a class must not become a class itself, and an
unrelated function's `class` variable is not the one a view renders. Literal
writers, referenced class methods, generated names and test selectors remain
separate evidence.

**Writing it as a scanner corrected the hand audit, and the two traps are worth
knowing before anybody writes another SCSS reader.** A parent has to keep its
leading dot: storing `.window` as `window` and expanding `&-floating` against it
yields a bare word no scanner looking for `.name` will ever see, which alone hid
eight properly styled rules. And the braces of `#{...}` are not the braces of a
rule - a walk that counts them tears
`.window-drag-catcher.window-resizing-#{$edge}` in half at the `{` inside the
interpolation, and both halves are nonsense; interpolations are masked before
the walk and then expanded against the maps their own file defines.

**The allowance list is the thing to watch.** It holds two kinds of entry - a
test hook, and an element's only class - and it is useful only while it stays
short. Adding to it is the last resort, after a rule and after deletion. Note
the kind that bites: **a class with no rule can still be doing work as a
selector**, which is why `transfer-level` was deleted as dead and then put back
once `dynamics.rs`'s own selector was found reading it. Ask whether a test reads
it, not only whether a rule styles it.

The scan still cannot prove that a selector matches the live DOM, including a
`:has()` reaching through a portal. It recognizes simple generated class
templates, not arbitrary runtime construction. Those cases need DOM assertions.

### "Patchbay" in `_matrix.scss` does not mean dead

The patchbay was folded into the routing matrix, and `_matrix.scss` still
carries prose from before that. **The prose went stale; the rules mostly did
not**, so the word is not a licence to delete — and the cases point both ways,
which is why this needs checking rather than a rule of thumb.

- `.graph-node` — **live.** Set at `routing.rs:2070` on device run heads,
  asserted at `help.rs:1010` and `:1017`. Its comment still calls it "the
  patchbay's node name". It has already been round this loop once: the class
  came off with the patchbay, the stylesheet kept the rule, somebody found the
  treatment dead-but-described, and it was deliberately *revived* onto device
  heads. A second reader deleting it on the strength of the word would undo
  that.
- `.link-toggle` — **very live.** It is the tick toggle itself, pinned by around
  ten selectors in `crates/e2e/tests/e2e/routing.rs`. Its comment describes it
  as "used in the patchbay matrices"; it is used in every routing cell.
- `.matrix` — set in exactly one place, `routing.rs:1252`. So the comment
  heading `.graph-node`, "the patchbay is a `.matrix` like every other",
  describes a plurality that no longer exists. See "One drawing, two matrices",
  which is the section that explains what did.
- `.matrix-end` — **the one that really was dead.** Three sites, no `.rs`
  setter, no e2e selector, orphaned since the fold.

So: **grep for a `.rs` setter and an e2e selector before believing any of it.**
Three live rules and one dead one all wore the same word.

## The audio path does not have the bug two audits went looking for

Recorded 2026-09-02 after two audits of the audio path, because a disconfirmed
hypothesis is worth as much as a confirmed one here and would otherwise be
rediscovered.

**What was hunted:** a buffer length and a channel count arriving from two
independently-updated places, equal every cycle until the one where a device is
reconfigured. That is the classic realtime indexing fault and the reason the
panic ban names indexing at all.

**It is not in `mixer/strip.rs`, `plugins/chain.rs` or `plugins/mod.rs`** - the
three files predicted, in two separate audits. What is there instead is a
consistent two-part discipline, and it is worth keeping rather than tidying:

- **Downstream, checked accessors.** `.get()`/`.get_mut()` on `Blocks`, `Outs`,
  `Aux` and `Signal` wherever a variable channel index is used, and an explicit
  `.min()` clamp before every raw slice. The few remaining raw `[]` indices are
  bounded by `api::MAX_CHANNELS`, `Insertion::TAPS` or `dsp::MAX_OUTPUTS`, or by
  a loop variable - never by a second independently-updated count.
- **Upstream, `zip`-based construction.** `Blocks::new` and `Signal::new` build
  their fixed-size arrays with `channels.iter_mut().zip(blocks)`, which
  structurally cannot run past either sequence's end. There is no length
  comparison to desync, because the count is never trusted in the first place -
  it truncates instead. That is a level stronger than clamping: it makes the
  failure inexpressible at construction rather than caught at use.

**So the remaining ~150 indexing sites in `audio_math.rs`, `plugins/reverb.rs`,
`dynamics.rs`, `limiter.rs`, `delay.rs`, `delay_line.rs`, `generator.rs`,
`mixer/playback.rs` and `mixer/buffers.rs` were deliberately left unaudited**,
and the indexing line of work is closed. Two clean audits of the three
most-likely files is the signal, and a proof-comment pass over 150 provable
sites would violate this file's own comment rule - a comment records a decision
somebody would otherwise re-litigate, not the mechanics of why an index is in
range.

**Reopen this only on evidence**, not on unease: an actual panic on the audio
thread, or a new site that indexes off a count it did not compute itself. If you
add one of those, the discipline above is what to follow.

## The audio thread may not take a lock

This shapes the whole control path and is the constraint behind most of its
apparent indirection.

- The cycle **hears** and may lock nothing: it copies into `mixer::Ear` and
  returns.
- `audio::control::deliver_controllers` **decides**, between cycles, where it can
  read the model — which mappings answer to a message, what a control is worth,
  whether a learn is armed.
- Levels reach a browser the same way: the cycle writes a lock-free cell
  (`mixer::strip`), and `GainSampler` publishes it.

Anything that moves a decision into the cycle is a priority inversion waiting
for a busy desk.

## The lock order, which holds today and is guarded by nothing

Audited 2026-09-02 by reading every function in `crates/livemix/src` that takes
more than one lock, counting a lock as *held* only where its guard is bound
(`let g = x.lock();`) rather than used as a statement temporary
(`x.lock().insert(..)`, which releases at the semicolon). **Fourteen pairs are
genuinely held at the same time and every one of them is acquired in the same
order everywhere.** There is no deadlock available in the tree as it stands.

The order the code keeps, written down so it can go on being kept:

    ports  ->  buses  ->  dcas
    ports  ->  graph_links  ->  plugins
    tracks ->  undo
    inbound -> outbound -> {claimed, writing}
    back   ->  front            (the spectra double buffer)

    stepping -> note_work       (async, added 2026-09-05)
    stepping -> tracks -> undo  (async into the pair above)

`shared::update_state` and `remove_port_inner` are the widest holders on the
model side, and `network::engine`'s `offered`, `open_own` and `stream_at` on the
network side.

**The last two are `tokio::sync::Mutex` and the rest are not**, which is the
distinction to keep in view when reading the list. They joined it on 2026-09-05
with the fix for two races on the note-edit path, and they are async precisely
because each is held across an `.await`: `stepping` serializes undo, redo and
complete `edit_notes` transactions, including remembering their actual inverse.
Acquire it before taking synchronous model guards, then take `note_work` for
each physical rewrite. Releasing it between file publication and remembering
would let a later edit publish first and reverse the history order. `note_work`
is held across the blocking task that reads, edits and publishes the file.

**Neither is reachable from the audio thread** - `undo`, `redo` and `edit_notes`
are all `async` and all called from the web layer - which is what makes them
admissible at all. **No synchronous guard survives an await**: the model locks
inside those functions are taken and dropped between awaits, not across them.
That is the property to check
before adding a third async lock here, because an async mutex held across an
await while a sync guard is bound is the one shape this list cannot survive.

**Nothing enforces this.** It is not a type, not a debug assertion, and not a
test; it is a property that has held so far because the people writing it were
careful. A single new `let` that binds a guard in the wrong order deadlocks the
desk, and it will do so intermittently and under load, which is the most
expensive failure this codebase can buy. So: **before binding a second lock
guard, check this list, and if the pair is not on it, add it here in the order
you used.**

Two things that keep the risk lower than the count suggests, and are worth
preserving rather than tidying away. `Engine::close` takes eleven locks and
holds none of them - every one is a statement temporary, deliberately - which is
why a function touching that much state is not the hazard it looks like. And
most callers take one lock, do the work, and drop it before taking the next.

## MIDI traffic reaches the monitor by explicit observation

- **A control port** — a MIDI *input* some controller is joined to. The cycle
  copies what arrives into `mixer::Ear` as well as metering it, and the pass
  between cycles hands it to `SharedState::on_midi_message`, which moves
  mappings and fills the traffic window.
- **An ordinary MIDI channel** — mixed on the audio thread and never passing
  `on_midi_message`. Watched buses publish their merged MIDI through
  `note_bus_midi`; observing a bus does not require a controller assignment.

Device/controller traffic and watched-bus traffic have independent bounded
histories, so a busy bus cannot evict a quiet device's messages. One sequence
orders both; the gap warning reports eviction, not intentional source removal.
Removing a bus retires its history under the same lock order as publication,
which prevents a late backend drain from restoring the deleted subject.

The browser replaces its cached history after reconnecting, because a bus may
have disappeared while it was offline. Polls carry both request ownership and
an epoch: an obsolete callback cannot restore a deleted bus, release a newer
request, or roll the displayed history back.

## What a mapping can name, and what draws it

*From the session that built it; see `worktree-midi-learn` in the log.*

**A `ControlAddress` is no longer only a strip control, a plugin parameter and
the panic.** It names six things, and the vocabulary is the whole of what makes
something learnable: a control that says what it is gets the right-click menu,
the surface, and MIDI learn without anything being added to a list.

| Address | Text | What it moves |
|---|---|---|
| `Strip` | `pi:<id>/gain` | a strip's own controls |
| `Param` | `fx:p:<id>:<plugin>/<key>` | one plugin parameter |
| `Plugin` | `fxs:p:<id>:<plugin>/enabled` | an effect's power switch |
| `Track` | `t:<id>/arm` | one lane of the track editor |
| `Route` | `r/send:<bus>:<port>:*:*` | one crossing of the routing matrix |
| `Global` | `g/play` | the desk itself, transport included |

Two rules that were paid for:

- **`data-control` is the whole mechanism.** `ControlMenu` listens once over the
  document and walks up with `closest("[data-control]")`, so making something
  learnable is putting its address in the DOM and nothing else — `Block::address`,
  `Slider`/`Rotary`'s `address` prop, or a bare attribute.
- **A crossing is named by what it joins, not by the link it made.** A
  `GraphLinkId` is minted per link and would not survive the link being remade,
  so `RouteAddress::Link` holds the end out in the graph, this desk's port and
  the channel — the same three things the cell under the pointer covers.

**The mappings window's filter stays unstored**, and lasts as long as the window
does. A longer life means giving `WindowKind::Midi` a payload, and a window's
kind is its *identity* - so a filtered and an unfiltered mappings window would be
two windows rather than one showing something different. What it would buy also
got cheaper: narrowing to a controller is one press from three windows now, so a
window reopening narrowed to whatever was read an hour ago would be more
surprising than useful.

### Two pieces of arithmetic moved into `api`, and why

A mapping can name a routing crossing, and the server has to be able to work one
with no browser connected. Both were the browser's; `web::components::graph` is
now a thin adapter over the first.

- **`api::crossing`** — what a graph link holds (`cell_at`, `cell_over`) and what
  pressing one means (`action`). The links arrive as a `&[crossing::Link]` **in
  identifier order**, because `cell_at` resolves a cell to the last rule that
  reaches it: two orders would be two answers to *which link is this crossing*,
  and the two ends of the desk would disagree about which one a press takes down.
- **`ChannelMap::covers` / `crossed` / `toggled`** — the same for an assignment
  crossing. `Routing::Msg::Toggle` goes through `routing::write_route`, which is
  what a learned mapping goes through too, so a press and a mapping cannot drift.

**The one thing a mapping cannot do that a press can, and it is deliberate.** A
crossing held by a rule *wider than itself* is not unticked; the matrix takes it
to the rules window, opened on the rule that answers for it. A mapping has no
window to open, so a mapping aimed at such a crossing does nothing at all.
`write_route` answers with the rule to *show* rather than with a change made, and
the caller decides. **This is a non-behaviour, not a bug** — if it should do
something, the answer is probably that it narrows the rule rather than presses
the crossing, which is a decision rather than an implementation.

### A mapping's range, and the strip that draws it

`api::MidiRange` is how much of a control's travel one mapping reaches, held in
the control's own integer positions and applied where the span is fetched
(`apply_midi_message`), so `midi_binding::apply` stays one function of a span.

- **The ends are not sorted.** A range whose low is above its high is a mapping
  inverted on purpose, and `apply` reads it that way round. `apply_wide`'s
  relative arm clamps to the ends *sorted* and takes its step from the width,
  which is what stops `clamp` panicking on an inverted pair.
- **`MidiRange::within` clamps rather than refusing.** A stored range has to
  survive a control whose span is not what it was.
- **A shift is clamped as a window, not end by end.** Clamping the ends
  separately squeezes the range flat against the end of the travel and there is
  nothing left to open it back up with. Tested both ways.
- **The strip is a reading until it is asked for.** It lies along a fader, so one
  that answered the wheel on the way past would turn a scroll over a mixer into a
  range nobody meant to change. *Edit range* on the control's menu hands it over.
- **It draws nothing where nothing is mapped**, which is what makes it affordable
  on every fader, knob and plugin parameter on the desk. That cheap half is the
  one that silently stops being true, so there is a browser test on both halves.

### `.midi-*` is two windows sharing a stylesheet

A `.midi-control` class already belonged to the traffic window, which is why the
mapping row's name and address are `.midi-subject-name` /
`.midi-subject-address`. Worth checking before naming anything `.midi-*`.

**A mapping stores `enabled` as `enabled`.** It used to be written inverted, as
`muted`, so that a row from before the switch existed would read as a mapping
that works rather than one gone silent; the version went to 4 and the inversion
went with it. There is one spelling now, and nothing to hold in your head at the
call site.

## What the manual's own tests pin

*From the session that rewrote it.* The help suite asserts things the prose must
keep, and they are invisible from the prose itself:

- **`00-introduction.md` must not contain the word "rule".**
  `a_search_crosses_the_manual_and_marks_what_it_found` relies on that to prove
  the search crossed pages rather than matching the page it started on.
- **`20-mixer.md` and `30-port-matching.md` must keep their ```livemix demo
  fences.** The demos are drawn with the application's own components, so a fence
  removed is a test that cannot find its control.
- **The page rail's links are asserted in order** by
  `the_manual_is_a_rail_of_pages_that_link_to_each_other`. Moving a link between
  pages moves that test with it.

## A controller, its protocol, and the ports that name it

**This retired three whole layers, so anything written before it that mentions
an ear's own port, a device row, a `control` flag on a port, or a `Connection`
is wrong. It has since been turned round once more:** `api::Controller` no
longer carries `control`/`mouth` at all - a port carries `controllers`, and
every question that used to be a scan over every controller asking *"is this
port one of yours?"* is a field read on the port.

**The cardinality is the part that got specified wrong, twice.** It was written
as `controller: Option<ControllerId>` on the port, and a first attempt reverted
on discovering that a port may be read by **many** controllers - which is
written down and tested in `shared/monitor.rs`, and is why the MIDI log's
subject is the controller rather than the port. That looked like a question for
the user and was not: a list on the port expresses the model exactly and loses
nothing. **A blocker that is really a wrong assumption in the specification is
worth one more look before it is escalated.**

Two consequences to know. A controller handed to
`Application::with_controllers` - only tests do this - names ports that were
never in a running desk, so its ports come in beside it through
`with_controller_ports`; a desk's own come back from the database already saying
which controllers read them, which is why the boot path needs nothing. And **a
controller can no longer name a port that does not exist**, which is a real loss
of expressiveness that cost eleven monitor tests, all of which were joining a
controller to a port id with no row. Nothing in the product relied on it: MIDI
arrives on ports the desk has.

**Settled by the user 2026-09-02, and this is the authoritative statement:** *a
controller has **one protocol**, and may have **many devices** connected to it,
all of which are expected to speak that controller's protocol.* So the protocol
is a property of the controller and never of a link or a device, and "which
protocol is this device speaking" is not a question the model asks - it is
answered by which controller the device belongs to.

Note what that does **not** say. It is one controller with many devices, not one
port shared by many controllers; the latter is what `Connection` was and it stays
retired.

**A controller's ports are ordinary ports, and the routing window treats them so
- verified in code 2026-09-02.** `control` exists always and `mouth` exactly when
`feedback` is on (`shared/midi.rs:232`, `reconcile_controller_ports`, which
branches on `held.feedback` for the mouth). In the matrix they are
`RoutingKind::Control(Input)` for the ear and `Control(Output)` for the mouth, and
`probes` builds them **identically** to `RoutingKind::Ports(direction)` - the same
`End::Port(own)` with a side - differing only by `control: true` on the `Line`.

They cross and they link by rule like any other port, with **one deliberate
restriction**: `Crossing::of` voids a control crossing unless the other side is a
machine node, returning `routing-void-control`. Against a device it yields
`Cell::Link`, the same graph-link cell an input or output port gets, obeying the
ordinary direction rules - a machine reaches the ear because its side is `Input`,
the mouth reaches a machine because its side is `Output`. A press writes
`RouteAddress::Link`, and `Linked::ByRule` is one of the states a cell reads, so
these are rule-held links and not a parallel mechanism.

So a controller port is wired the way an input or output port is wired. What it
cannot do is cross to a bus or to another livemix port, which is right: a
controller talks to hardware, not into the mixer's audio graph.

There are two links, not three:

    external MIDI node  <- Rule ->  Controller

- A **`Controller`** (`api::controller`) is what a person means by "my
  Minilab": a name, a colour, an order, whether it is shared, which protocol it
  speaks and whether it has feedback. **It names no ports** - that reference
  runs the other way, and `api::Port::controllers` is the list. The ports in the
  middle are not things anybody makes or joins by hand.
- **`Connection` is gone**, and with it a port joined to a controller by hand. A
  controller still *has* a control port, and a mouth exactly when `feedback` is
  on; what changed is who says so. See *A controller, its protocol, and the
  ports that name it*, which is the authoritative statement.
- **The server owns the lifecycle**, the way `Bridge::reconcile_ears` restates
  the ears: `SharedState::reconcile_controller_ports` makes sure every
  controller has its control port, has a mouth exactly when it asks for one, and
  that a port whose controller has gone goes with it. A port identifier is the
  server's to draw, which is why this cannot be a browser writing a config row
  and hoping.
  - **A client cannot say what a controller's ports are**, and since the row
    carries nothing about ports it could not if it tried -
    `set_controller_config` existed only to stop that and is gone.
    `a_stale_row_cannot_take_a_controllers_ports_away` stays anyway, because the
    pass that follows a client's write is still free to get it wrong: writing
    the row and reconciling used to make a second pair and orphan the first.
  - `retire_port` is `remove_port` with origin `ChannelId::NONE`, so a
    desk-initiated removal reaches **everybody including the client that
    pressed**. `remove_port` excludes the asker, which is right for a removal
    the asker performed and wrong for one the desk decided.
- **`MidiMapping` and `Subscription::local` name a `ControllerId`**, not a port.
  A controller is the mapping namespace, so controller 7 on one desk cannot
  collide with controller 7 on another; and a controller taken up over a link
  has no local port at all, which is why nothing downstream has to know the word
  "peer".
- `SharedState::on_midi_message(port, data)` notes the traffic against the port
  and then fans out to `on_controller_message(controller, data)` for every
  controller that owns it. A remote controller has no port, so the message path
  could not go on taking one.
- The backend still has `Bridge::reconcile_ears`, restating
  `Processor::set_ears` from `SharedState::control_ports` every pass.

**"Surface" is a different thing and is not a controller** — and the converse
holds just as hard: **a controller is never called a surface.** A `Surface` is a
grid of borrowed controls (`WindowKind::Surface`, `SurfaceId`,
`components/surface.rs`); a controller is a physical MIDI device. Each is
itself, in prose, in identifiers, in l10n keys and in `data-test` attributes.

**Both directions are stated because both were being got wrong**, and a sweep on
2026-09-06 found the second more often than the first: a MIDI device called "one
control surface" in `ControllerId`'s own doc, in `state.rs`, in `mcu.rs`, in the
manual's MIDI chapter. Everybody who wrote one had read the rule above and taken
it to permit the reverse. A third error rides with them - **the mixer is neither
one**, and was being called both; it is the mixer, the desk, or a workspace.

**One protocol per controller. Settled by the user, repeatedly, and closed.**
A controller speaks one protocol and every device on it speaks that protocol;
there is no protocol on a link, on a device or on a connection, and a
controller half in MCU and half in raw MIDI is not a thing this desk says. An
interview in August 2026 asked for one and it was not built. **Do not put this
back on any list, and do not ask about it again** - it has been answered more
times than it was worth asking.

**There is no `MidiDevice` and no settings MIDI tab.** A row there was a rule
and a name that nothing on the server read: naming a device wrote an inert row
and no port appeared anywhere. What replaced it:

- **The controllers page** (`web::components::controllers`,
  `WindowKind::Controllers`) is where a controller is made, named, coloured,
  ordered, shared, given its protocol and its feedback switch — with the remote
  half, where a controller another machine shares is taken up, beside it. There
  is nothing to join or detach.
- **The rules window** is where a port is pointed at hardware.
  `midi_devices::AddDevice` is the machine's own list of MIDI hardware as a
  press, and what a press writes is an ordinary rule on the port, editable by
  hand afterwards. `midi_devices::offers` is the reading behind it: a node is a
  device *unless the node is a bridge*, in which case `port.group` splits it and
  `port.alias` names the parts.
- **Inputs and Outputs are where a controller is patched, not the routing
  matrix.** A controller carries nothing that is *mixed*, so it has no line on
  the routing matrix at all: `End::Controller` and the connection crosspoint are
  gone. In the patchbay a column whose port a controller owns is drawn as **the
  controller** — its name, its colour, its pair of meters — which is the whole of
  what "an external node is patched straight into a controller" means on screen.
  `controllers::owner(global, port)` is the reading; `graph_links` uses it where
  it builds a `Column`.
- **An MCU controller is *decoded*, not matched** (`api::mcu`). The assignment
  is the protocol's — strip 3's fader **is** pitch bend on channel 3 — so
  `learnable` on an MCU controller writes `Trigger::mcu`, the named control, and
  a message the vocabulary has no word for is not learnable at all rather than
  falling back to the raw form. A fader is fourteen bits, which is why
  `midi_binding::apply_wide` exists and why `apply` is it at `MIDI_MAX`.
  `McuControl::control` is the same table read backwards, for the monitor, which
  folds what arrived and keeps no bytes.
- **Feedback runs through the controller, and the encoding is the controller's**
  (`audio::control::deliver_feedback`). The mapping names a controller, the
  controller names its mouth (`SharedState::controller_mouths`, which carries
  the protocol **and checks the port still exists**), and a message goes out only
  where the protocol the mapping was learned over is the one being spoken.
  Nothing in the path matches a rule. `Feedback::told` is kept on the *control's*
  scale, not seven bits: folded, two positions a fourteen-bit message tells apart
  become one number and the second is never sent. `McuControl::feedback` is
  deliberately not total — a V-pot is an endless encoder with no position, and
  its ring is a control this vocabulary does not name.
- **Traffic history and current controller values clear independently**
  (`shared::monitor`). A `MidiSource` is keyed by `MidiSubject`. A controller line is
  written **once per controller as the message arrives**
  (`on_midi_message`'s fan-out), carrying the port it came in on, so rewiring
  afterwards cannot rewrite what the log says happened. `clear_midi_monitor` is
  the log alone and `clear_controller_state` is one controller's fold; the second
  must leave the history intact: resetting a controller's current values does
  not erase what it previously sent.
- **A controller carries two MIDI meters wherever it is named**
  (`controllers::ControllerMeters`): yellow in (`$meter-midi-color`), red out
  (`$meter-midi-out-color`, a red of its own — `$meter-over-color` already means
  *this is the loud one*, which is a different claim). Each band is the loudest
  of that side's ports through `MeterProps::with`, which takes the reading across
  all of them and advances the motion once, so a controller's bar decays exactly
  as a strip's does. **The pair obeys the band it is in**: `Channel` takes a
  `controller` prop and draws them itself, `line = !vertical`, so a turned column
  head gets the vertical pair rather than two horizontal bars bolted beside it.

Other things worth knowing about the path:

- **Every line of the matrix carries an ellipsis** (`Routing::ellipsis`), and
  every one of them is live. It holds the settings of whatever the line is an
  end of — a strip's dialog, a controller's, an effect's own window — and the
  press that removes the end where this desk made it. Every cell of a kind
  carries it or the columns stop lining up, which is the user's rule for this
  matrix. It *was* disabled on an effect's line with a sentence saying why,
  which left an expanded plugin carrying two ellipses side by side: the one
  inside the `chain-slot`, which works, and this one, whose whole behaviour was
  to explain that it had none. A press that only justifies itself is worse than
  an absent one, and absent is what the alignment rule forbids.
- **`Processor::tell` queues into `Processor::told`, not into the channel**
  (`882733fe`), and the cycle merges it in *after* `PortChannel::begin`. Begin
  empties an acquired channel's events, so anything written there from the
  control plane is wiped before it publishes — and the failure is silent: the
  port is acquired, the publish succeeds, and it carries nothing.
- **A feedback port is published to every cycle**, being a strip, so "was it
  published to" no longer distinguishes a message from a silence. Anything
  asking whether the desk spoke has to read the *events*.

## House vocabulary for tables, adds and removals

Three rules that hold everywhere, not only where they were last applied:

- **`.data-table` is a *reading*** — a column of names beside a column of
  values, only read (`_data_table.scss`, `inspector`). A list where rows are
  edited, acted on, and added to is an **entity table**
  (`_entity_table.scss`): `.entity-table` (columns from `--entity-columns`),
  `.entity-row` (`display: contents`), `.entity-name`, `.entity-cell`,
  `.entity-edit`/`.entity-input`/`.entity-area`, `.entity-actions`,
  `.entity-action(-primary)`, `.entity-ghost`, `.entity-empty`,
  `.entity-heading`. Borrowing the reading table and overriding its grid is how
  the controllers list came out wrapped onto three lines twice. The row press
  itself is the `row-action` mixin, shared by both tables because it is one
  gesture. **`components::EntityTable`** builds the wrapper, the empty state
  and the ghost add from this vocabulary - the controllers, midi mappings,
  peers, retired and raw tables are converted; `inspector`'s `.data-table`
  sibling still hand-writes its own wrapper and wants the equivalent
  treatment once one exists for a reading table.
- **A view narrowed to one thing says so through `FilterBar`**, and states
  the warning above a form through `Banner` - `components::filter_bar`/
  `banner`, both introduced 2026-09-03. `FilterBar` draws `.phrase` (the
  label and a `filter_bar::chip` naming what it is narrowed to, reading as
  one sentence) beside `.actions` (the way out, and any extra press a view
  offers only while narrowed); a chip wears the same colour the thing it
  names is drawn with everywhere else. `Banner` is `Note`'s louder twin - same
  parts, `.banner.banner-warning`, said before the fields it is about rather
  than beside one.
- **An add is a ghost where the thing goes, and it is a bare `+`.** Never a
  button labelled "+ Add" in a heading. At the foot of a table that is
  `.entity-ghost`; in a matrix it is a **ghost line in the grid**
  (`.matrix-ghost`) on the axis this desk owns — both axes of the routing
  matrix, and **the column axis only** in the patchbay, where the rows are
  somebody else's hardware. Where more than one kind of thing can be made, the
  press opens a **menu** rather than growing into a row of buttons
  (`Routing::add_menu`, `GraphLinks::add_menu`).
- **A destructive press goes through `<Confirm>`**, which says what the act
  *costs* rather than asking whether you are sure, and opens against the button
  that armed it.
- **A new entity with a colour gets one from `Style::seeded`** — a random hue at
  the one saturation and lightness the desk draws every colour it chooses at,
  stepped by the golden angle so a run of them reads as a set. One rule, in
  `api`: a port takes it off its identifier in `SharedState::add_port`, a
  controller off its own in `controllers::add`, and the four channels a fresh
  desk ships with are seeds 0 to 3 (`config::CHANNELS`).

## The routing bar's three runs, and the one that overlaps on purpose

Each side of the bar carries three runs: **who made the end** (`RoutingOrigin` -
internal or external), **what it carries** (`RoutingSignal`), and **what kind of
thing it is** (`RoutingKind`). They are separate runs because they are separate
questions, and a person reaches for them at different times.

**`api::is_synthetic` is the whole of the first one's reading.** It lives beside
`SYNTHETIC_BIT` and `REMOTE_BIT` in `api`, because the two constants partition
one id space and the surface and the daemon must not spell that bit test twice;
`network::remote` imports it rather than keeping its own.

**Internal and external mean *livemix made this*, not *this is not hardware*.**
Another program's softsynth is external alongside a USB keyboard. That line is a
fact livemix sets when it publishes a node, where the other would be a guess off
a port's properties - and a filter that guesses is a filter that is sometimes
wrong about your own gear.

**The overlap with the kind run is real, was left standing, and is drawn rather
than hidden.** Every kind but *Devices* is livemix's own, so turning *external*
off and turning *Devices* off narrow the same rows. Reconciling them would have
meant narrowing only the device run, which contradicts the rule that the toggle
narrows the whole side and would make *internal* mean one thing for a device and
nothing at all for a bus. So the redundancy stays and the bar explains it: a kind
switch that is lit with nothing left to draw greys and says
`routing-origin-hidden`, the same treatment `routing-unreachable` already gives a
column the rows can no longer reach. It keeps the answer the person set, so
turning the origin back on brings back exactly what was there. **A control that
is on and doing nothing has to say so; that is the rule, not this instance of
it.**

## One drawing, two matrices

The routing matrix and the patchbay are the same grid with different meanings in
the cells, and the user's rule for them is that they stay that way: *"It is very
important that the matrices are styled similarly and uses the same classes even
though they offer slightly different functionality."* Three things follow, and
each of them was two answers before.

- **A narrowing is per axis, and a head press narrows the axis that head
  stands on.** `RoutingFilter` is
  `{ from: RoutingEnd, to: RoutingEnd, effect, seed }` (`ui::window`), where
  `RoutingEnd` is `All | Port | Bus | Device`. It was two
  `PortId`s plus a `bus` and a `device` answering for *both* axes, so pressing a
  bus or a device took the whole grid and a port narrowed by its own direction
  rather than by the axis it was pressed on. Every run kind now asks the one
  question, `end.allows(RoutingEnd::Port(id) | Bus(id) | Device(id))`, and
  `Msg::Narrow` composes through `RoutingFilter::with_end` so the other axis is
  left as it was found. `Run::narrows` carries what a head press means.
  - **The chip and the clear belong to that axis's group of the bar**, and the
    clear (`Msg::Widen`) releases only its own axis.
  - **An effect is the exception and is named in both groups.** It is a line
    inside a run rather than a run, with an end on either axis — its detector
    across the top, its outputs down the side — so it narrows neither. It is set
    from the effect line's own menu (`routing-only-effect`) and from a plugin's
    window, never from a head.
  - **Stored as tokens** in `StoredFilter`: a bare id is a port, `bus:` and
    `node:` prefix the others, and the retired `bus`/`device` fields are still
    read onto both axes so an arrangement written before this still loads.
- **`met` is about the machine, not about what the axis drew.** A port draws its
  far-side line — the one meeting the machine on the axis it does not route from
  — only where there is a device to meet. Reading that off the device runs *this
  axis had built* meant a narrowing to a port, which draws none, took the
  far-side line with them: the two controller presses pin a port on exactly that
  axis, and both opened a blank side. It asks `graphs.ports` directly.
  - **Which is why those presses pin the far axis.** A control port is one of
    livemix's inputs, so what feeds it is a device *output*, and device outputs
    are rows (`RoutingAxis::machine`) — so `Set control device` pins the port
    across the top and leaves the machine down the side to choose from.
    `Set feedback device` is the mirror.
- **A press asking where something is wired seeds the bar, one axis at a time.**
  `RoutingFilter::wiring(axis, end, pinned, facing, carrying)` pins one end on
  the axis the *question* names — `To` is what feeds this end, `From` is what it
  feeds — and writes a whole `RoutingKinds` into `RoutingFilter::seed`, which the
  window manager spends when the window opens or is retargeted. The pinned side
  is switched to the kind that draws the end it pinned; the facing side to the
  kinds that end can meet, plus one signal where those are the devices.
  - **Per axis, because the two axes want different answers.** The seed used to
    be one `RoutingSignal` thrown onto both sides. That said "MIDI devices" over
    an axis narrowed to a controller's port — an axis that draws no devices at
    all — so the switches there were narrowing nothing while reading as a filter
    the window was applying.
  - **What may meet what is read off `Crossing::of`, not listed a second time.**
    The machine feeds an input and an output feeds the machine; an input feeds
    buses and outputs; a bus feeds outputs. `strip::Wired::matrix` is the one
    place that mapping is written down, and `strip::Wired` is what a strip
    reduces to — a send is its port, a route strip is its far end, a DCA is
    nothing.
  - **The signal comes off the end, not off the press.** An audio port asking
    what feeds it gets the audio half of the machine. Only a control port is
    always MIDI, which is why the controllers page is the one caller that names
    a signal outright.
  - **Every strip carries the pair** — `routes-in` and `routes-out`, wearing the
    two arrows a controller's own presses wear. A controller keeps one press per
    port, and that is not an inconsistency: the control rule voids everything a
    control port meets except the machine, so each of its two ports has exactly
    one question worth asking.
- **A filter stands at the head of the axis it narrows** (`.matrix-filters`,
  `.matrix-filters-side` for the rows and `.matrix-filters-col` for the
  columns), and it is a **cell of the grid**. Both matrices had it somewhere
  that could not say which axis it was about: routing's two runs were one bar
  over the whole grid, distinguished only by the word heading each, and the
  patchbay's was in the *corner* — the one cell belonging to neither axis. There
  is no way to stand over one axis from outside the grid.
  - The run at the head of the **rows** is stacked, and that is not a style
    choice: it spans the columns of names, which are as wide as the names in
    them, and a run of toggles laid across would set that width instead.
  - **Two toggles, not a closed choice.** The patchbay's `Signals` was a
    segmented `All / Audio / Midi`, where routing asks the same kind of question
    — *which kinds am I looking at* — with independent eye toggles. `All` was
    the state where neither had been switched off, which two toggles say by both
    being on. A filter that can empty a view has to survive emptying it, which
    is why the run is drawn in the empty state too.
- **The presses that open a run out stand in a band of their own, against the
  ticks** (`.matrix-acts`, `.matrix-acts-col` turned): the column between the
  names and the grid down the side, the row between the column names and the
  grid across the top. A press *inside* a name cell is placed by whatever the
  thing is called, so a run of them scatters — which the patchbay settled for
  its rows twice (`9b3140a6`, `bd9df36b`) and both matrices now do on both axes.
  - **Drawn where there is nothing to open, and greyed** (`Opener::empty`,
    `graph_links::open_press`): a band of controls is read by running a finger
    down it, and a run that left one out moved its other press into the missing
    one's place. `aria-disabled` and no handler, never `disabled` — a disabled
    control is dropped from hit-testing, so the sentence explaining why it is
    inert is the one thing a hand cannot reach.
  - It offers to open, never to close. A run with nothing in it can arrive
    *open*, and a greyed press wearing the close glyph reads as a way back that
    has been taken away.
- **An axis label reads the way its axis does.** `To` is turned
  (`.matrix-axis.turned`) and stands in the band at the head of the run of
  turned column names; `From` heads its own filters, a row head being read
  across. `To` used to be a horizontal chip wedged into the row of turned names,
  in the column of *row* names — naming the columns from inside the block that
  names the rows.

**Omit and force off, for a controller-connected output port.** It already
stands on the `To` axis with every crossing into it voided, so that column of
pure voids is drawn either way, and `reaches` *calls* `Crossing::of` rather than
copying it, so changing the answer later costs nothing. **Gap declared, not
filled:** no browser test covers the disabled switch.

**The signal filter is grouped with the devices switch and hidden with it.** Cost
known and accepted: on a desk with nothing plugged in, the filter is
unreachable.

## What is stored, and how

- One keyed table of `key -> JSON`, `Global` or `Session` scope. **An id lives
  inside its key** (`controller[<id>]`), which is what makes stored ids stable
  across a restart.
- **A payload-carrying enum must be internally tagged with named fields.**
  Measured, in `api::stored`'s tests:

  | shape | via `musli::value` | via JSON |
  |---|---|---|
  | externally tagged, any payload | yes | **no** |
  | internally tagged, **named** fields | yes | yes |
  | internally tagged, **tuple** payload | **no** | no |

- **A stored key survives a rename of everything around it.** The bar along the
  top was renamed from status bar to toolbar on 2026-09-06 - the module, the
  types, the props, the messages, the tests, the `data-test` marks and seventeen
  l10n keys - and `api::ConfigField::StatusBar = "status-bar"` **stayed exactly
  as it was**, with the reason written at its use site on `ToolbarConfig::KEY`.
  A renamed key reads as a *missing* key, a missing key means show everything,
  and so the rename would quietly put every item a person had put away back on
  the bar. *Stored setups are dropped, not migrated* is paired here with *silence
  is the failure to avoid*, and this rename has no loud failure at all: the
  `VERSION` envelope guards payload shape, not key names. `ConfigField`'s one
  rule is that the variant name is the stored text, so the variant cannot be
  tidied either.

- `MidiMapping` stores its address as **text**, and that is the right shape
  rather than an inherited one. An address is a path, it round-trips through its
  own `FromStr` and `Display`, and it is **typed by hand** in the mapping field -
  so text is the form it already exists in everywhere else. Storing it
  structurally would mean a second spelling of the same thing.

## Nothing runs but the commands you type

There is **no CI, no git hook, no `justfile` or `Makefile`, and no pre-commit
config** in this repository, and nothing is ever pushed, so adding a workflow
would not change that. `crates/tools` is a code generator, not a gate. The gates
are `cargo fmt`, `cargo check`, `cargo test` and the SCSS compile, and they run
because somebody typed them.

**`cargo clippy` is run nowhere at all** - not in a document, a manifest or a
script. This has one consequence worth knowing before you try to enforce a rule:
a `[workspace.lints.clippy]` entry does nothing here. `clippy::` lints are tool
lints, which rustc accepts and ignores, so they never fire under `check`,
`build` or `test`. Writing `unwrap_used = "deny"` into the root manifest would
look like a guard and be inert.

**So a rule that has to be enforced is enforced by a test**, because tests are
the only thing that runs. `l10n::tests::every_key_is_one_something_asks_for` is
the house pattern: it walks the crate's own `src` at test time and asserts a
property over the sources themselves. It also carries the guard such a test
needs - `assert!(count > 100, "the scan found N, which means it stopped working
rather than that the application stopped having any")` - so that the check fails
loudly when its own walk breaks instead of passing over an empty scan. Copy that
assertion along with the shape; a source-scanning test without it is a test that
quietly stops testing.

**The two sweeps that walk the most are `crates/sweep`**, which `crates/web`
takes as a dev-dependency and `tools` calls as `check-classes` and `check-l10n`
- the same reading, once with an assertion behind it and once with somewhere to
print. The guards went into the crate rather than staying in the tests, so both
callers get them. It is a shared crate and not a shell-out to `tools` because
what makes `cargo test -p web` the gate to reach for is that it needs no wasm
target, and `tools` would put `reqwest` and `image` in front
of it.

## Testing

**Run targeted suites only, while anybody else is working.** From the user, and
it is a standing instruction rather than advice: there is no value in running
anything wider than the tests covering the change in hand. Several sessions
share one checkout, one target directory and one build lock, so a broad run
costs everybody else their build and buys the runner nothing they did not
already know. `cargo test -p <crate> <filter>` and `cargo test -p e2e -- <name>`
are the shapes to reach for; a full sweep is the co-ordinator's to ask for, when
the work is done and the tree is quiet. **After a fix, the browser suite is
`cargo test -p e2e -- --last-session`**, which runs what the last run left
rather than all of it.

Two corollaries worth stating, because both have cost real time here:

- **Do not re-run a suite to feel better about a commit.** A targeted run that
  passed is the evidence; running it again after deleting an unrelated test is
  ceremony, and on a shared machine it is somebody else's compile.
- **A failing build is not automatically yours.** In a shared tree the crate you
  depend on may be mid-edit by another session — `cargo test -p e2e` failing
  inside `crates/api` is theirs to fix, not a thing to work around. Check `git
  status` before debugging.

- **`cargo test --workspace` and unfiltered e2e belong to whoever is
  co-ordinating.** They share one target directory and one lock, and the e2e
  suite wants a Trunk-built `crates/web/dist`.
- The cheapest complete sweep is two commands, not three:
  `cargo test --workspace -j 4 --no-fail-fast && cargo test -p e2e --lib`.
- **Default e2e fixtures do not process signals.** Twelve `midi::` tests once
  stayed green while MIDI input was dead. Use `Setup::internal_audio` for actual
  internal delivery, and a native-backend probe for transport and scheduling.
- Fixtures exist for what a browser cannot press: `Setup::graph`,
  `Setup::timings`, `Setup::midi`, `Setup::mapped`, and `Session::send_midi`
  for an arrival *while the run is going*. To test meter levels, run the internal
  engine and play through the UI into the port the browser created.
- **A crash during boot reports nothing but a timeout** (`e2e/src/lib.rs`). An
  application that dies while being restored takes the watcher with it, so the
  most explanation-worthy failure has the least to say. The comment recording
  that this cost an afternoon of bisecting is kept deliberately.
- **The DSP chart is not drawn at all in a narrow dock**, and it needs the
  `timings` fixture; without either, a check on it passes by finding nothing.
- **A suite is blind to its own erosion.** A deleted assertion, a weakened rig,
  an added `#[ignore]` all sweep *green*. When a diff removes lines from a test,
  say why before it lands.
- **`cargo test -p web` runs the l10n suite**, which scans every key: one bad or
  unasked-for string turns it red. It also enforces prose rules — an em dash in
  a string that is read on screen is rejected as "a clause wanting a conjunction".

## Do not run livemix instances

Not to reproduce something, not on a scratch database and a spare port. Write a
test and probe through that. Probing what the *platform* does is different and
encouraged — two `TcpListener`s settling a question in five lines is not
standing up a mixer.
