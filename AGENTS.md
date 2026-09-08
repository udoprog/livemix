# livemix

A low-latency PipeWire mixer: a realtime audio engine, a SQLite-backed
configuration store, a websocket API, and a Yew (WASM) mixing surface.

`.github/copilot-instructions.md` predates several refactors and is stale.
Prefer this file.

**The user runs the builds and the tests. Do not invoke expensive `cargo`
commands; `check` is fine.** Report what you changed and let them verify. An
explicit instruction from the user overrides this.

## Documentation style

There is no line limit for this file. Preserve the rationale for non-obvious
decisions. Remove repetition and descriptions that simply restate the code;
do not remove useful explanations to meet a length target.

Use ordinary engineering language. Name the component, action, and consequence
directly. For example, use "older format" for stored-data versions and "return
value" for a function result. Distinguish a button from a click or pointer-down
event. Avoid metaphors, rhetorical headings, and personifying the code.
Keep actual API names, domain terms, and user-visible labels unchanged.

Document types and functions concisely. Do not add a comment to every field or
enum variant when its meaning is clear from its name and uses.

An exception is a field with a non-obvious unit, sentinel, or invariant that
cannot be inferred from its uses. First consider whether a better name would
make the comment unnecessary.

## Workflow

Complete tasks one at a time and add appropriate tests, especially e2e tests.
Run targeted tests when authorized, then make a concise commit describing the
change and validation. Do not add a Co-Authored-By trailer or a Claude-Session
link. Remove completed or rejected tasks from the backlog. Do not stash changes
to investigate an unexpected edit; assume the user may have edited the file.

Data models and internal interfaces may be redesigned, including changes that
discard stored data. The project is still in development; do not preserve an
unsuitable design solely for compatibility. Complete the conversion across all
layers and update the affected tests in the same change.

Backward compatibility with older stored configurations is not required
(user decision, 2026-09-03). Increment the format version and ignore unsupported
configurations rather than maintaining a migration path. The user accepts losing
saved mappings during development in exchange for a better data model.

Apply that policy as follows:

- Use a versioned envelope to reject an unsupported configuration as a whole.
  State in the commit which older formats are no longer read.
- Remove compatibility code that distorts the current model, such as inverted
  stored fields, alternate parser syntax, or fixtures used only to produce
  obsolete formats. Track this cleanup on the kanban board.
- Report unsupported data at load time. Avoid silent, individual row failures.
- Keep ordinary defaults for missing fields. The user explicitly retained the
  six defaults in `api` on 2026-09-03, including MIDI disabled for a port without
  `midi_enabled` and the default for a peer row without an address. These do not
  distort the model and must not be proposed for removal again.

**Edit source with the editing tools, not with inline scripts.** A `sed` over a
source file is how a splice lands on the wrong match; see *Anchor a splice on
text that appears once*.

## Crates

| Crate | What it is |
| --- | --- |
| `api` | The wire contract: endpoints via `musli_web::api::define!`, plus shared value types (`PortId`, `BusId`, `Kind`, `Insertion`, `ChannelMap`, `Channel`, `Direction`, `Color`) and their `sqll` column impls. |
| `midi` | MIDI 1.0 parsing, Mackie Control note definitions, and controller-value interpretation. `api` re-exports these types, including `api::McuControl`. |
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
| `cli` | `livemixctl`: terminal control of the mixer through the same websocket API as the browser. |
| `e2e` | Browser-driven tests. |

Keep `crates/locales`, even though runtime code does not depend on it. The
tools still generate it, and the user chose to retain it on 2026-09-07. Do not
propose removing it again.

## Data model and code locations

The same entities are represented in five layers. Changing one usually means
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

### Strip identity and keyed configuration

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

The same storage pattern applies elsewhere: a **track** row is its two targets (`id, kind, port_id,
bus_id, feed_*`) with the rest in `track_config` (`TRACK_ROW`); a **take** row
is `(id, track_id, recording_id)` with `at`, `offset`, `len`, `ord`, `mute` in
`snippet_config` (`SNIPPET_ROW`); a **plugin** row is `(id, host, kind)` with
`insertion`, `ord`, `enabled`, `output` in `*_plugin_config` (`PLUGIN_ROW`).
Targets, foreign keys and `kind` stay columned because a half-load would be
wrong rather than merely defaulted — a take on the wrong lane, not a take at
nothing — and because the indexes are on them.

**A link row stores its two endpoints**, with settings in adjacent keyed tables:
`bus_input_link_config` (`SEND_ROW` — a send carries a strip's worth, because a
send *is* a fader), `bus_output_link_config` (`BUS_OUTPUT_ROW`, the map alone)
and `port_output_link_config` (`DIRECT_OUT_ROW`, the map and a tap point). The
keyed table carries the pair and cascades from it. **A missing `channels` key is
`ChannelMap::AUTO`, not `NONE`** — zero is the never-written sentinel and means
*unset*, where `NONE` is a route somebody silenced.

**A graph link has no table**: it is `graph-link[0x1f]` in `port_config`
(`api::graph_link_key`/`graph_link_of`), holding a whole `api::GraphLinkConfig`
as one JSON object, preserving the rule's tree structure. The port's own cascade takes its links with it, and
`Key::GraphLink` carries the port because a removal has to name the row after
the link is gone from shared state. `ClientEvent::GraphLink{Updated,Removed}`
carry it for the same reason. It is also the one keyed row anything *deletes*
(`Op::RemovePortConfig`): every other key is written rather than removed.
**A rule writes its empty list.** `Rule::always()` is `{"type":"all","rules":[]}`
and it has one representation. It used to be `{"type":"all"}`, because the old
`graph_links.rules` column was serde's and serde left an empty list out, so
`All` and `Any` carried `#[musli(Text, default, skip_encoding_if = is_default)]`
to keep writing what serde had written. That is gone with the column.

**Scope serialization attributes to the intended format.** Those attributes
were qualified `Text` because, when unqualified,
they took the field out of the *binary* encoding too, and a variant of a tagged
enum whose every field is skipped is one the descriptive decoder reads off the
end of. Every request carrying an empty rule was then refused by the server
without a word - and `AddGraphLink` sends `Rule::never()` and nothing else, so
**adding a rule did nothing at all**. Skipping a field on a variant that has no
other is the shape to be careful with.
`api::tests::a_rule_survives_the_wire` guards both directions.

**A recording row stores only its identifier** and everything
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
because the allocator is fixed everywhere the value is used; the alias avoids
repeating it in each signature (`api::ValueExt`
for the readings, `api::value_from_json` for the way back). The serialization requirements are:

- **Serialize text identifiers using their displayed representation.** The `id!` macro's types
  encode by hand over any mode, testing `TypeId::of::<M>() == TypeId::of::<Text>()`
  the way musli tests its own: binary carries the `u64`, and anything textual —
  the stored JSON — carries the URL-safe base64 a log line, a filename and a
  surface's token all use. Transparent over the `u64` it was a bare number, which
  is not what an identifier is named by anywhere else.
- **Decode stored values through the type's implementation.** `ValueExt::decode::<T>()` is the common
  entry point — `as_i64`/`as_f64`/`as_bool`/`as_string` are it with the type filled in,
  and a structure (`GraphLinkConfig`, every versioned settings envelope) comes
  back the same way. Define each type's text representation in its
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
- **Compare numeric meaning, not the decoded storage type.** JSON cannot tell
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

A key held down on the device belongs to the connection that struck it, and the
desk writes the note-off into the queue when that connection goes: a browser
closed, reloaded or dropped by the network never sends the release itself, and
retiring the queue answers the device moving rather than the browser going. Two
browsers playing the device release only their own keys. A note-off the queue
had no room for is kept as a debt on that queue and written by the next release
or strike, ahead of it: the connection is gone and will not ask again, so a
dropped entry is a key held down until the device or its routing next changes.
The debt goes with the queue it was struck into. The same ownership
answers a pitch held in the piano roll, one layer down: there what is sounding
is known only to the audio pass, so the loss is queued for the pass rather than
worked out on the desk side.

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

**Retain pending note releases until the next accumulator accepts them.** All 2048 keys and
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
there is no legacy encoding of the control.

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

### Plugin parameters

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

Resolve related parameters in the parameter's module and use that function in
the DSP, browser plot, and displayed value. For example, `expander::ratio_of`
configures the shaper, defines the plotted curve, and supplies
`format_value`. Separate calculations can make the UI describe a processor
that differs from the one actually running.

Gate mode uses an infinite expansion ratio. Keep it as a separate `gate`
`.chip` in the ratio row (`plugins::Extra`), while `ratio` retains its
1..20 range. Mapping infinity onto the slider would compress the useful 1:1 to
6:1 range into too little space. When gate mode is on, display `∞:1` and
disable the slider without losing the ratio to restore when gate mode is off.
A `range` of `-SILENCE_DB` maps to exactly zero through `from_db`, so
display `∞ dB` rather than `144.0 dB`: it means complete attenuation.

`hold` keeps the detector open for a fixed time after the level drops.
`hysteresis` sets a lower closing threshold to prevent repeated switching
near the opening threshold; a hold timer alone cannot solve that problem.
Resolve the closing threshold through `expander::threshold_of`, shared by
the shaper and detector, just as they share `ratio_of`. Zero hysteresis uses
one threshold in both directions. The shaper stores `open` per channel for
the Schmitt-trigger behavior. `Shaper::compute` retains its stateless fast
path when neither hold nor hysteresis requires state.

`key_low_cut` and `key_high_cut` filter the detector input without changing
the processed signal. For example, they can prevent low-frequency kick leakage
from opening a vocal gate. At `MIN_HZ` and `MAX_HZ`, `KeyBand` creates
no filter section, avoiding extra detector cost. Filter each channel before
the stereo fold: the fold rectifies the signal, so filtering afterward would
filter the envelope instead of the source audio.

### Pitch shifting and frequency shifting

`plugins/shift.rs` is the delay-line shifter and the period search that locks its
window, and both the voice changer and the pitch shifter run on it. The shifter
used to be a *voice* — `voice::PITCH`, with a `cents` control the editor showed
and hid by which voice was picked, which combined two distinct plugins under one interface. It is `PluginKind::Pitch` now, and the voice changer has neither.

`12-TET` and `Hertz` both use the delay-line pitch shifter and multiply
every partial by a single ratio. They specify that ratio differently;
`pitch::ratio_of` and `ratio_from_hz` perform the conversion.
`Frequency` adds a fixed frequency to every partial, which changes the
harmonic relationships. It uses two all-pass chains in quadrature and a
quadrature oscillator. The editor shows only controls used by the selected
mode. Switching processing paths fades the wet signal down and back up;
switching between the two harmonic modes does not (`pitch::is_harmonic`).

Choose the shortest period whose correlation is within `OCTAVE_MARGIN` of
the best score. Integer multiples of a period can correlate just as well,
making the highest score sensitive to noise. A delay window can tolerate a
multiple of the true period, but `Hertz` mode cannot: detecting an octave
too low produces an incorrect pitch ratio. Refinement spans three decimated
steps because the low-frequency coarse search contains barely two periods
and can miss the optimum by that much.

The eight all-pass coefficients were obtained by search and verified by
measurement. Phase error between the chains leaks the unwanted sideband.
`the_analytic_pair_is_equal_and_square` and
`the_two_chains_stand_ninety_degrees_apart` check the response. A previously
copied coefficient set was 13 degrees off; validate replacements numerically
rather than relying on their source.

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

**Only input-port chains can send plugin taps to a bus, because of cycle order.** The order is `read_inputs` → `mix_buses` → `merge_buses` →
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

Plugin outputs render only when a chain, tap, or visible meter needs them.
Otherwise their meters read silence. The frontend uses
`components::PluginOutsWatch` with `api::SetPluginOutViewRequest` and
`RemovePluginOutViewRequest`. Watches are keyed by `(client, view)`,
removed on disconnect, and replayed by `initialize` after a backend restart.
`Processor::refresh_taps` adds watched outputs to the rendered set.
Include the main output: the chain may sum multiple outputs, so its in-place
buffer is not necessarily the main output's meter source.

**Plugin inputs and outputs both have meters** — `api::SampleTarget::PluginIn`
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

Plugin ports disconnected from the chain can be routed explicitly. Each input
can use a strip as its key source (`api::PluginKey`, an input index and a
`KeySource`; `port_plugin_keys` / `bus_plugin_keys`,
`api::SetPluginKeyRequest`). Outputs appear on the routing matrix's source
axis with their taps.

`RoutingFilter::effect_port` opens the matrix with the plugin's host strip
pinned on the relevant axis: rows for an output/source, columns for an
input/destination. Expand the plugin's ports on that axis and leave the other
axis available for choosing a connection. `Routing::showing_effects` uses
the pinning state; filtering to an effect without pinning either axis shows
its ports on both axes, as the line menu's *only this effect* action requires.

Choose or remove a key's source in the routing matrix. Choose its tap point
on the input row in the plugin editor (`plugin-key-tap`), available once the
key exists. Assigning a key disconnects the input from the chain; clearing
the key reconnects it. This must be one operation because the chain takes
precedence when connected, so assigning a key alone would have no effect.
An input with neither a chain connection nor a key reads silence
(`Aux::silent`, `Blocks::silence`).

### Plugin channel width and chain routing

`api::PluginWidth` is either `FOLLOW`, matching the host strip's width,
or an explicit channel count retained when the plugin moves. Following the
host gives the expected mono/stereo behavior without manual configuration.
The setting uses `ConfigField::PluginWidth`,
`api::SetPluginWidthRequest`, and `fx-width` in the editor's routing
section.

**So the chain is a route like any other, and carries a `ChannelMap`.** One per
port per side, in `ChainPorts` beside the joined mask; unset is the natural fold
between the two widths, which is the whole of what the chain used to be. Both
sides' maps are stored packed into one row each — `ConfigField::ChainInChannels`
/ `ChainOutChannels`, one port per sixteen bits, `ChainPorts::channel_bits` —
because a map per port is five rows on every plugin otherwise.

`Chain::process` maps the strip into a scratch buffer at the plugin's width
and maps connected outputs back into the strip. The `straight` fast path
processes in place when widths match, the chain feeds the plugin, only its
main output is connected, and both maps are unset. This common case avoids a
second buffer and copies in both directions. Each `Slot` owns its scratch
buffer, provisioned on the control plane to avoid realtime allocation.

The routing matrix represents the chain with `End::Chain`, `Cell::Chain`,
and `api::RouteAddress::Chain`. Its *In chain* row uses the strip's width
and can expand into individual channels. There is one chain endpoint per host
per axis, shared by all plugins on that host. It is a source for plugin inputs
and a destination for plugin outputs. `Crossing::of` permits connections
only to plugins on that host; the endpoint represents the local signal at each
plugin's position, not a general routing destination.

`set_plugin_chain_crossing` updates both channel mapping and connection
state. Clearing the last crossing disconnects the port; enabling a crossing
reconnects it, just as an empty tap map disables that route. The port-row switch
and matrix cells must reflect the same state.

`plugins::chain_map` renders a grid of the matrix's `LinkToggle` controls
under a plugin port row. It uses the same channel layout, `plus` for an
available crossing, and link glyph for a connected crossing. Show the grid
only when mapping choices exist. A plugin at the strip's width with natural
one-to-one wiring needs only its port row; `keys.rs` can still identify
that row by the port name.

Plugins support custom names through `ConfigField::Name`,
`api::SetPluginNameRequest`, and `plugin-name` in the editor.
`Plugin::tag` displays the custom name or the kind's short tag on the mixer
strip. `Plugin::title` uses the custom name or full kind label in window
titles and confirmations. This distinguishes multiple instances of the same
plugin on one strip.

### Buses, direct outs, sessions

Mixer-view visibility stores only hidden exceptions: every strip starts visible,
and showing one again removes its exception. The former positive `shown` set
served only a test-only hidden default. Mixer-view envelope version 4 drops
version 3 per-session view settings with a warning; it does not drop the desk's
channels, routing, recordings or strip settings.

A bus is a *mix*: sources summed at the bus's width, one master strip (pre-chain
→ fader+balance → post-chain), then handed to each destination. Both sides carry
a `ChannelMap`.

**A direct out routes between ports without a bus** (`port_output_links`,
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

### Default mixer configuration

`Db::load` initializes defaults only when `ports`, `buses`, and
`dcas` are all empty. `Config::default_desk` creates four stereo input
channels, `Ch 1` through `Ch 4`, with `CHANNEL_STYLES` colors and
sends into the `main` bus. The bus routes to a stereo `main` output port.
Stereo defaults preserve common desktop sources without requiring the user
to discover the width setting first. Sends provide faders and a visible place
in the mix, unlike direct outs. `Config::new` creates only the session and
bus, with no input/output arrangement.

The default mixer demonstrates sends, buses, and outputs so a new user can
understand the routing before learning how to create those entities.

`Db::persist_initial` is the only full-configuration persistence path.
Update it whenever either constructor adds an entity or route, including bus
links and direct outs. Browser fixtures use `Db::without_default_desk`
to skip the default arrangement (see **Browser tests**).

## Recording tracks

A **track** is bound to a strip (`api::TrackTarget`) and a point on it; that pair
answers both directions — it captures what arrives there and plays back summed in
at the same point. A **feed** (`api::TrackFeed`) *replaces* the tap as
destination; unset means the tap, resolved in the one place, `Track::feeds()`, on
both sides of the wire. The two rings are built to two widths
(`tracks::Formats`). A take whose width or rate disagrees is **refused**
(`api::Fold`, default `Fold::Refuse`); `Fold::Natural` folds on the disk side
(`file::fold_block`). No resampler.

**A lane selects which signal types it captures from its tap** - `api::TrackCapture`, stored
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

Changing a lane's capture selection replaces only the affected stream's ring
and finishes only that stream's take. The exchange compares audio rate/width
separately from MIDI timestamp rate, for capture and playback independently.
The disk side claims formats and replacement ends together on each pass; a
replacement end also detects a disable/re-enable between passes whose final
format equals the old one. Retain the unchanged rings as well as the takes:
replacing an audio ring while keeping its file would lose queued samples.

Reproduction: add and arm a stereo input, enable MIDI in its configuration,
open Tracks, start recording, then choose Audio from the lane menu's capture
selection while it is recording Both. Previously this finalized the audio take
and opened another. Disarming a separate MIDI lane already worked; browser
regressions cover both actions and deliberate transport stop.

**Determine capture availability separately for audio and MIDI.** The picker draws
all three answers and greys the ones the point cannot give, and **what is lit is
what would be recorded now rather than what is stored** - a lane left at both on
an audio channel reads audio, because saying "both" there would be the setting
reading itself back rather than an answer.

Recording and `tracks::import` place takes without adding undo entries.
`DrawTake` records `Undo::DropSnippet`, since drawing a take is an
editable gesture that should undo in one step. The empty editor uses the same
request to create a take with its first note; separate requests could leave
an empty take if the note write fails. All paths use `place_recording` and
write the file before the database row. A row referencing a missing `.lmid`
would create an empty, uneditable take, while an unreferenced file can be
handled by the reaping pass.

**Editing is non-destructive**: a move writes `at`, a cut leaves two rows over
one file at different `offset`s, and a file is *set aside* once nothing names it
(`tracks::store::reap`). Audio is `f32` WAV under `$XDG_DATA_HOME/livemix/tracks`
(or the `tracks` config row), named `<timestamp>-<SnippetId>.wav`.

**Nothing in livemix unlinks a take.** `tracks::retired` is the only thing the
reaping pass may do with audio: move it to `<tracks>/removed/` and write a
`.removed.json` note beside it carrying `api::RetiredPass`. Only the Settings
page (`SettingsTab::RetiredTakes`, `api::RemoveRetiredTake`/`RemoveRetiredTakes`)
deletes for real, on a press.

`RetiredPass` identifies which operation set a recording aside. The removed
`RetiredReason` enum had one variant and duplicated that information in a
column whose text never varied; the common explanation belongs above the list.
Add another reason field only if a distinct case cannot be expressed by the
pass, such as replacement by a new recording.

The `removed/` list controls retention of recordings set aside by any path,
including undo eviction. Retain them until the user restores them to a lane or
deletes them explicitly; their lifetime is not the undo-history depth.
Use one implementation to enumerate recording references.
`History::recordings` once checked only a snippet's first part, incorrectly
treating crossfade material as unreferenced. Undo eviction and history
protection now share `Undo::recordings`, including deleted lanes and all
parts of deleted takes. Deduplicate recordings before retiring them because
multiple snippets may reference one file. MIDI recordings use the same
retirement metadata as audio but have no associated audio peak file.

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

**One gesture is one undo step and one redo step.** Selection move, delete and
paste each send one batch request (`MoveSnippetsRequest`,
`RemoveSnippetsRequest`, `CopySnippetsRequest`). Quantize collects the per-part
note edits into one `EditNotesBatchRequest`. The server records the resulting
steps in one `Undo::Batch`, rather than remembering each take or part separately.
A drag that also restacks includes both changes in the same batch.
`apply_undo` builds a batched inverse for redo and omits empty inverse or retry
batches. This groups the gesture without changing the partial file-failure rule:
successful changes remain applied and failed parts remain retryable.

**Capture every affected take before mutating its order.**
`reorder_snippet_step` in `shared/shared/state/tracks.rs` snapshots the placement
of every take whose `ord` will change, under the track lock, before assigning
any new `ord`. Capturing only the selected take before restacking and its
neighbors afterward records a mixture of old and new order values; undo can
then restore duplicate orders and the wrong playback priority. Keep capture and
mutation as separate passes under the same lock.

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

Publish take edits as `ClientEvent::Snippet{Updated,Removed}`.
These events trigger `restate_arrangement`, persistence under
`Key::Snippet`, and `SnippetUpdatedEvent` with `at`, `offset`,
`len`, and `ord`. `TrackUpdatedEvent` carries no takes. Using it for
`reorder_snippet` previously skipped persistence and browser updates and
left read-ahead playback permanently stale because `lane.played` still
matched the old arrangement hash. When a take moves between lanes,
`move_snippet` must also call `restate_lane` for the old lane: resolving
the take after the move finds only its new lane.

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

### Auditioning a pitch from the piano roll

Pressing a key on the piano roll's keyboard sounds that pitch through the lane's
own playback destination for as long as it is held, so what a note is about to
be can be heard without playing the take back (`api::AuditionNoteRequest`,
`SharedState::audition_note`, `Playbacks::audition`). It is sound only; note
entry is a separate path and is unaffected. `web`'s `release_audition` covers a
press that ends without a key-up — the pane closing, the pane being opened on
another lane, the lane going away — which otherwise left `key_note` set and the
keyboard refusing the next press.

**The destination is resolved on the server and is never carried from a
client.** The request names the lane, the pitch and the velocity and nothing
else; `Playbacks::audition` reads where that lane plays back at the moment of
the strike and stores it on the `Audition` entry, and the release follows the
stored destination rather than resolving it again. A destination sent over the
wire would already be a cycle old by the time the release followed it, and a
release delivered where the strike never landed leaves the note down. The owner
is server-side for the same reason: entries are keyed on `(owner, lane)` where
`owner` is the connection the request arrived on, so two browsers on one lane
hold their own pitches and neither one's release closes the other's. A client
has nothing useful to say about either value.

**A held pitch does not follow its lane.** `Playbacks::want` compares each
audition against the lane it was struck on; a lane repointed, switched to
carrying audio, or deleted ends the audition and hands what is still sounding to
`owed`. Nothing is restruck at the new destination — the key that is down was
pressed on a particular feed, not on whatever the feed becomes next.

**`Playbacks::owed` is the release path for two different senders.** It began as
the lanes': note-offs a lane owes a destination it has stopped feeding, since
`Playback::poll_events` runs only while the lane is still in the set and still
carries notes, so deleting it or pointing it elsewhere takes the release path
away with the notes still down. Auditions use the same list for the same reason,
because a dropped audition entry has no later pass of its own — `Playbacks::want`
pushes when the lane moved, `Playbacks::release_auditions` when the connection
went. `play_events` drains what is owed to a destination ahead of anything new
and retains what the destination could not admit this cycle, so an undeliverable
release is a debt rather than a lost note-off, and a browser whose lane was also
repointed still has its pitch closed where the strike actually landed.

**A lost connection is queued for the audio pass rather than answered on the
control side.** A browser closed, reloaded or dropped by the network never sends
its release, and the lane-side releases above do not cover it. What is still
sounding is known only to the pass, so `remove_client` queues
`Auditioned::Gone` and wakes the loop — the same path a press takes, needing no
second mechanism — and `deliver_auditions` turns it into `release_auditions`.
Presses the pass has not played yet go with the connection instead of being
played and then released. That sweep also bounds the queue: it removes the
owner's previous entries, and the index is a slab key that is handed out again,
so an undrained queue holds at most one `Gone` per connection that has ever been
open. This is why `Gone` is exempt from the `AUDITIONS` cap that a press is held
to — a press dropped for want of room is one nothing would have heard, but a
dropped release is the stuck note the mechanism exists to prevent. Regressions:
`a_lost_client_releases_the_pitch_it_was_holding` and
`a_lost_client_leaves_another_browsers_pitch_where_it_was`, which drop the
connection rather than asking for a release.

**`deliver_auditions` runs before the cycles, where `deliver_controllers` runs
after them.** The distinction is what each one acts on: `deliver_controllers`
interprets what a cycle heard, while an audition has to be in place before the
next cycle plays. Behind `run_stream` a press would wait out the quantum it
arrived in. `ClientEvent::AuditionReady` exists to wake that loop, so a press is
heard as the key goes down rather than when the graph next has something else to
do. Both backends order it this way (`audio/platform/pipewire/mod.rs`,
`audio/platform/null.rs`).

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

**A route receives playback injected at or before its source tap** —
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

### Recording storage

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

A waveform response describes the requested range, but the take may have
changed before it arrives. Three checks are required:
- `tracks::continues` treats only growth at the end as a continuation.
  A shortened take can otherwise appear to need no fetch and remain stale.
- `Peaks::absorb` checks both `origin` and bucket index before appending.
  A cut can renumber buckets, allowing an old response to match a free index
  for the wrong audio.
- `waveform::Grid` clips to the played range and visible recording window.
  Its stride follows viewport span, and groups align to absolute recording
  frames, so cache growth does not regroup closed visible samples.

While a take is being written its **finest level only** lives in shared state,
published as appends (the in-progress bucket is never published, so nothing is
replaced); coarse levels are folded on demand over complete groups
(`Peaks::fold_from` rounds down where `build_levels` rounds up). Once it stops it
is a sidecar file, written once; a missing or undecodable sidecar is rebuilt by
reading the WAV.

`SnippetPeaksResponse::answered` is false when no data source was available,
such as a missing tracks directory, missing take, or unreadable summary.
Without it, those cases are indistinguishable from a valid silent range:
both return a bucket, origin, and no samples. Treating an unavailable response
as silence prevented further requests. `Tracks::resolved` checks the flag;
the retry cap handles takes whose waveform remains permanently unavailable.

`api::SampleFormat` / `recordings.format` **describes** a file and is read-only —
nothing sets it. `Float32` is `0` and the safe answer. Import is `POST
/tracks/import` (`tracks::import`): bytes stored as they arrived, refused before
anything is written, and **the file goes down before any row names it** (the
`RecordingId` is drawn in the route). `file::read_frames` divides integer samples
by `SampleFormat::scale`, the magnitude of the *negative* rail.

## Event flow

`SharedState` mutators push `ClientEvent`s (`shared/client.rs`); the audio
backend, each websocket and persistence all drain the same queue.

Iterate clients through `Inner::live_clients`, which releases the clients
lock before dropping upgraded handles. The collection stores `Weak`
references, and `client::Inner::drop` calls `remove_client`, which takes
the same non-reentrant `parking_lot::Mutex`. Dropping the last strong
reference under that lock can deadlock the control plane. The web server also
stalls because `serve` runs in `Application::run`'s `select!`; audio
can continue from lock-free state, making the failure appear limited to the
UI. Short-lived `livemixctl` connections exposed the race more readily
than persistent browser connections. The regression is
`shared::tests::a_client_may_be_dropped_by_whoever_is_walking_it`.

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

Clients discard events attributed to their own channel because they have
already applied the requested change locally. Any additional server-derived
change must therefore be unattributed. Enabling the virtual instrument once
attributed its new graph node and port to the requesting client, so that client
never displayed them even though other browsers did. Test such requests with a
real client channel; unattributed test requests cannot expose the bug.

Use `SharedState::as_desk` when a request creates, publishes, or removes an
entity the caller did not identify or construct locally. It reports the change
as server-generated, allowing the requesting browser to receive it.
`a_browser_that_asks_for_the_device_is_told_about_it` covers this behavior.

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
- **Recreate managed links when they disappear while their rule remains active.** `pw-link -d`, a patchbay, and
  the server tearing one down because an endpoint blinked are one event
  (`StreamEvent::GraphLinkRemoved`), and none of them says the *rule* — or the
  device switch — has changed. `Bridge::note_graph_link_removed` forgets the
  handle and marks the reconciler dirty; the next pass finds the slot empty and
  asks again. It has to look in **two** places: a rule's links live in
  `graph.created`/`by_object`, a device's internal wiring in `Device::links`.
- **Handle link-creation failures explicitly.** a removal reaches the bridge through the registry losing a global, and a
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
- **Discover and support adoption of links created by other clients.** Three words, and they are three things: a **graph link**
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
- **Distinguish absent endpoints from pending endpoints** (`Endpoint::Absent` /
  `Pending`, from `Bridge::strip_endpoint`). A channel a rule names that the port
  no longer has is settled and its links come down; an id the registry has not
  handed over is no answer at all and the links stand. Read as one `None`, a rule
  reconciled a moment too early took its own links down and — the pass having
  just cleared `dirty` — never put them back. Anything pending re-dirties.
- **Do not classify expected startup silence as an xrun.** The way out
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
- **Do not publish empty MIDI sequences; they can exhaust the output buffer pool.** A MIDI port's ordinary state is that nobody has pressed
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

### Separate PipeWire device nodes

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

**Advertising `EnumPortConfig` requires implementing port reconfiguration.** WirePlumber configures every `Audio/Sink`/`Audio/Source`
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

### MIDI device and node identity

**Identify MIDI devices by ports rather than assuming one device per node.** PipeWire's ALSA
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
`alsa:seq:default:client_NN:{playback,capture}_0`, which contains the transient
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

### Backend configuration and UI terminology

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

**Apply buffer size and sample rate in one request** (`ForceQuantumRequest`, one
`ClientEvent::ForceQuantum`): each metadata write re-drives every driver in the
graph, so sending them apart is two re-drives for one press with a moment in
between where half of what was asked for is in force. `enforce` covers both. On
WASAPI the rate is `MATCH_FORMAT` — it moves the shared-mode *engine*, so there
is no resampler at all — and is refused outright while another application holds
the engine, which is an ordinary answer and reported as one.

### WASAPI stream negotiation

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

**The mixer cycle size and endpoint periods are independent.** The cycle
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

**The clock endpoint follows the same buffering rules**, and was until `074a75b`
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

## Realtime scheduling and shutdown

**The audio backend runs on a dedicated thread** — `Application::run` spawns it with
`thread::Builder::new().name(AUDIO_THREAD)` and hears back over two `oneshot`s.
A blocking task is a borrowed thread, which is not something to hand a scheduling
policy to.

**Restart the audio backend after a PipeWire disconnect.** A PipeWire restart ends the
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

**Resolve scheduling policy on the control plane and apply it on the appropriate thread.** The thread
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

**With `realtime::SELF_MANAGED`, `sync_realtime` only publishes the requested policy.** On Windows the answer for an audio thread is MMCSS (`realtime::ProAudio`,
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

## Control address syntax

`api::ControlAddress` has one text format, used in stored mappings, saved surface cells,
`data-control` attributes and clipboard text. Use these prefixes and targets:

| Entity | Syntax |
| --- | --- |
| Input or output port | `in:` / `out:` |
| Bus, DCA or send | `bus:` / `dca:` / `send:{bus}:{port}` |
| Track, global controls or crossing | `track:` / `global/` / `route/` |
| Effect parameter or switch | `fx:{host}:{plugin}/` / `fxs:{host}:{plugin}/` |
| Chain host within an effect address | `port:` / `bus:` |
| Target after the `/` | `gain`, `mute`, `solo`, `trim`, `balance`, `polarity:{channel}`, `analyze`, `tap`, `monitor`, `record` |

The 2026-08-31 change deliberately removed the abbreviated forms
(`pi:`, `po:`, `b:`, `d:`, `s:`, `t:`, `g/`, `r/`, `pol:`,
`bal`, `safe`). Older mappings and surfaces using them no longer resolve.
`control::tests::an_address_is_spelled_in_words` checks both the supported
syntax and rejection of the old forms.

Keep `ControlStrip`'s `Display` implementation and
`mix_view::StripKey::to_token` consistent. They encode the same strip identity
in stored payloads. They previously diverged after an API rename;
`mix_view::tests::a_strip_token_is_spelled_as_an_address_spells_it` now derives
its expected text from `ControlAddress` instead of duplicating a constant.

Identifiers display as base64: `in:AAAAAAAAAAc/gain` refers to port 7.
`FromStr` also accepts decimal, which supports hand-written fixtures.
Code matching displayed addresses must account for base64.
`components::address_field` also matches control names so users can find
controls without knowing their encoded address.

## Client-side state updates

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

### Component change detection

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
to the client that made it** — see *Client-side state updates* above.

### Reuse existing widgets and form components

Reuse existing widgets before adding new ones. Shared controls make interaction
consistent and avoid duplicate implementations.

Buses and ports independently configure audio `Kind` (including `None`)
and `MidiEnabled`. A channel with both disabled is valid. Use
`Carries::configured` for control availability and meter bands; use the
backend's published `carries` for actual signal activity. Disable individual
controls that do not apply rather than removing them. Omit unavailable meter
bands. DCAs remain configurable.

The user retained the 11.52px chain-map and section labels as legible
(2026-09-07). Do not propose enlarging them again as a defect.

`NumberSelect` displays help only with `headed=true`; its default is false.
Pass `headed` when supplying help that must be visible. The virtual
keyboard's velocity hint was previously hidden because this prop was missing.

Do not label a MIDI-channel picker `Ch`, which already identifies mixer
channels such as `Ch 1`. The keyboard uses a number on the picker and a
full description in its menu. Keep short channel labels M, L, and R unchanged
across languages; the full names remain localized (user decision, 2026-09-07).

Use compact entity tables for editable lists, with consistent row actions and
visible drag handles. Reuse the applicable styles rather than inventing a grip
class. `.tracks-grip` and `.tracks-head-grip` are defined in
`_tracks.scss`; the removed `.plugin-grip` had no styling. Controller
handles use the same row-action sizing, padding, and hover treatment as their
neighboring controls. Put explanations in `<Help>` or `<Note>` details
instead of inserting long paragraphs among controls.

### Pre/post-fader visual cue and tooltip text

Chain slots, visible insertion gaps and routing-matrix effect bands use the
same cue: pre-fader is red with diagonal stripes; post-fader is green and solid
without stripes. The hatch distinguishes the sides without relying on red/green
colour perception. `pre-fader-tint` and `post-fader-tint` in
`crates/web/style/_mixins.scss` own both the tint and pattern. Reuse them with
`$fader-tint` (22%) normally and `$fader-tint-keen` (44%) for hover or active
insertion targets so the cue has consistent strength across these surfaces. The pre-fader
hatch uses `--toward-fore`, making it dark on light themes and light on dark
themes; the post-fader mixin clears the background image.

In the matrix, apply the cue to `run-band.effect`, not the former `chain-slot`
markup. Keep it off routing crossings: their link, plus and minus glyphs describe
connection state, not position relative to the fader.

Keep the tooltip and screen-reader explanation in the shared
`crates/web/locales/en-US.ftl` strings: `strip-chain-before-fader` says
“runs before the fader (red tint with diagonal stripes)” and
`strip-chain-after-fader` says “runs after the fader (green tint, solid without
stripes)”. Strip slots and matrix effect bands insert this text into their
engaged/bypassed `title` tooltips alongside the effect name and action; insertion
gaps use it in `fx-add-here` while adding. Preserve both the processing order and
the visual description so the cue has an explicit textual meaning.

### Menu rows with `ui::MenuItem`

Build menu rows through `ui::MenuItem`, which renders `<menu-item>`.
Unlike a native button, this custom element requires explicit focus, keyboard,
disabled-state, and interaction behavior. The component supplies:

- `tabindex="0"` for focus and `ContextMenu::walk` navigation.
- Enter and space activation through `onkeydown`.
- A `disabled` class and removal of `onclick` when disabled.
- The `menu-item` interaction styles.

`ContextMenu::walk` selects
`button:not([disabled]), [tabindex]:not(.disabled)`. Preserve that contract;
a `[disabled]` attribute alone does not disable a custom element.
Use `strip::MenuRow` for strip-menu rows with an icon, label, and test ID.
`select::choices` also uses `MenuItem`.

### Form toggles and routing toggles

`components::Toggle` renders `<toggle>` for form controls.
`ui::pressable` provides shared activation behavior.

- Include `@include center`: custom elements do not center their children
  like native buttons.
- `LinkToggle` renders the routing matrix's `div.link-toggle` connection
  cell. It is a different control; its CSS class is also used by e2e selectors.
- Toolbar actions that open or clear a view may use `<toggle>` without
  `pressed`. Reserve `pressed` for controls with an actual on/off state.
  Examples include `logs-folder`, `midi-monitor-all`, and
  `midi-monitor-clear`.
- Use `InlineToggle` and `<inline-toggle>` outside forms, including
  matrix corners and window titlebars. It shares `press`/`said` behavior
  without inheriting form styles such as minimum height. Do not reproduce it
  by undoing `<toggle>` styles property by property. `ControllerName`
  is one example, using `toggle.controller-name-press`.

### Spacing and padding

Use parent `gap` from the `$padding-*` scale for spacing between siblings,
not padding or margin on individual children. The scale starts at
`$padding-xxs` (1px).

Use one padding value for equal insets or two for block/inline insets.
Text boxes commonly use `$padding-xs $padding-sm` because equal insets can
look too narrow at the sides. Do not use three- or four-value shorthand; name
intentional asymmetry with properties such as `padding-block` and
`padding-inline-start`.

Fixed-height controls (`toggle`, `.btn`, `block`, `.input-text`)
use `control-height` and `padding: 0 $padding-lg`. Additional vertical
padding can break that sizing.

Keep structural padding where it reserves space or aligns elements:
`help-body` reserves its scrollbar, `.rules-marker` aligns with a bordered
field, and `.matrix` reserves a column. Document those non-obvious cases.

### Context-menu ownership and labels

Use the subject's icon, such as `StripTarget::icon` or `End::icon`, rather
than an ellipsis as the menu's identifying icon. Add an `icon()` method to
the subject when needed.

Open an entity's context menu on that entity. Strip menus open by right-clicking
the name band, which retains `data-test="strip-menu"`. Browser tests use
`TestDriver::context_press_nth` through `strip_menu`.

Do not repeat a section heading inside the menu it opens. Use
`headed=false` when a `menu-label` already supplies the heading, and put
`<Help>` beside that heading.

Group navigation rows by destination window. Wiring actions open the matrix;
Mixers actions open a mixer view. Use *links* where the action concerns matrix
connections to avoid confusing it with the mixer’s *Feeds* view.

### `ContextMenu` positioning and render retries

`ContextMenu::rendered()` measures its anchor and changes the popover from
`visibility: hidden` to visible. The first measurement may return `None`
because the anchor reference is not yet attached. The component does not
schedule its own retry; a subsequent props change causes another render.

Memoizing a `ContextMenu` or `Confirm` callback can accidentally remove
that retry and leave the popover invisible. Keep `on_forget` and
`on_forget_cancel` in `main.rs` unmemoized unless another mechanism
guarantees a retry until positioning succeeds. These dialogs are not hot paths.
This failure was measured as one `rendered()` call with no anchor and no
later call.

Also account for `VNode::PartialEq` comparing `NodeRef` values:
`children: Html` may compare unequal every render even when callbacks are
stable.

### Editable fields and local draft state

Yew's `Value::apply_diff` compares a controlled input's live DOM value with
its prop and rewrites it when they differ. A component repainting on meter
frames can therefore erase each keystroke if it passes only the model value.

Keep a local draft in `components::NumberField`. Initialize it from the
model and resynchronize only when that model value changes.
`components::Number` defines range, units, and conversion. It is shared by
standalone numeric form fields and `Select`'s `custom` option. A custom
field derives its test ID from its picker, such as
`analyzer-range-custom` from `analyzer-range`.

Display `Number::unit` beside the field using `unit-db`, `unit-hz`,
`unit-frames`, `unit-seconds`, or `unit-units`. The tooltip can then
explain the field's purpose instead of compensating for a missing unit.

### Container-controlled icon sizing

Set `--menu-glyph` on the container and read it from `.menu-glyph` or
`.menu-tap`. The same glyph can then use 1.1em in a header and 1.5em in a
choice row without an ancestor selector that breaks when it moves.
`--lead-edge` on `toggle.segmented-row` uses the same inheritance pattern
for color.

### Icon and flag elements

Use `<icon name="check">` with `icon[name="check"]` rules in
`_icons.scss`. Flags use `<flag code="US">` and `_flags.scss`.
Keep modifier classes such as `menu-glyph`, `danger`, and `chain-add`.
A button contains an icon child; it does not take a `class="icon"`.
The class audit rejects that obsolete class.

Icons use `height: 100%` and `aspect-ratio: 1`, so their container must
provide a height. If an icon disappears, inspect the container before replacing
the glyph. A controller handle once had an unstyled class, causing its
`bars-3` icon and drag target to collapse while dropping still worked.
The existing `@include row-action`, including
`icon { height: 0.9em }`, supplied the missing sizing.

### Font-size scales and inheritance

Only `body`, `menu`, `strip`, `.matrix`, `.rotary`,
`help-body`, and `.form-help-bubble` set absolute `$font-size*` values.
Descendants use these relative tokens:

    $text-xs .5   $text-sm .7    $text-detail .8
    $text-row .9  $text-base 1   $text-lg 1.25    $text-xl 1.6

Do not introduce arbitrary `em` font sizes or additional scale steps.
Use the nearest token. Other accepted declarations are `inherit`, the
reset's `100%`, and the strip-name `clamp`.

The removed `$text-note` value of .85 was only 6% from either neighbor,
and its uses never appeared beside those neighbors. Most moved to
`$text-detail`; `.window-title` uses `$text-row`. A new scale step
requires a visible distinction in the same context.

`em` resolves against the parent's font size, not another rule on the same
element. An override of `.entity-heading` at `$text-sm` uses
`$text-base` to restore the parent size, not `1.5em`.

Trace inheritance and cascade before changing a ratio. `.filter-bar`,
`.plugin-editor`, and `menu-item` establish relative bases; matrix filter
labels inherit from the bar. The Gate chip must override the later generic
`.chip` reduction. An explicit `1em` is needed when it overrides a
different rule. Menu hints use a further .9 of their row size.

### Sends and Feeds terminology

*Sends* are a strip's outgoing routes; *Feeds* are incoming routes.
Older screenshots used *Feeds* for the opposite direction.
Keep `Flow::Sends` and `Flow::Receives`: they describe signal direction
independently of the displayed labels.

A mixer switches to its routes view in place, allowing separate mixers to show
different routes. Keep the top bar available while that view is active, even
when the normal bar is hidden and the mixer is locked, because it provides
the way back.

### Frontend event and layout pitfalls

- Pointer capture retargets compatibility `click` and `dblclick` events to
  the capture target. Use `elementFromPoint` when the operation needs the
  element under the pointer. This affected piano-roll velocity resets.
- Remove `pointer-events: none` when decorative content becomes interactive.
  It prevented the editor keyboard from receiving any events.
- Clicking a non-focusable element does not necessarily blur an input.
  `range_strip.rs` uses a document `pointerdown` listener during editing
  and checks `Node::contains` against its `NodeRef`, as
  `control_menu.rs` does. A selector matching an ancestor would incorrectly
  treat focus outside the strip as still inside.
- Flex items with `min-height: auto` and visible overflow retain their
  content height. The absence of `flex-shrink: 0` alone does not prove that
  rows collapse. The overflowing session picker was measured and its rows kept
  their height.
- Compare a failing layout with its smallest instance before blaming font
  scale. `.form-value` overflowed even without a size override; the shared
  fix was `overflow-wrap`.
- Call a view's `ensure` when its session ID changes, not on every context
  update. Yew retains a window across session changes, so `create` alone
  misses registration in the new session. Calling `ensure` for every
  `SetMixView` instead recreates rows deliberately moved out. Missing rows
  can produce a correct default title through `name_of` but no entry in
  `listed()`.

### Render-path performance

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
  iterator; an intermediate `collect::<Vec<_>>()` adds an unnecessary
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
  database already saying so. See *Controllers, protocols, and associated ports*.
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

  **This applies to every captured value, not just context handles.** A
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
  abort described under *Actionable test diagnostics*. `help.rs` is the file
  to leave alone - its two are below the return.

The measurement, when it is not obvious which of these is costing: the frame is
the budget, and a view that cannot be read in a profile is one that should have
been split.

### Direct-child selectors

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

**Use the existing `_glyphs.scss` overrides.** It is used after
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

### Icon sizing and layout alignment

Three rules from one commit's fallout, `4af3dbb3`, which cost six reports.

**A border override does not remove a ring.** When an edge is converted from
`border` to `@include ring(...)` it becomes a box-shadow, and every `border: 0`
and `border-color` written to undo or recolour that edge stops working in
silence. A box-shadow answers to `box-shadow: none` and to nothing else -
`.chip-dashed` already uses this approach. That commit converted eight rules and
left `toggle.toolbar-item` with the border the change was meant to remove. **Grep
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

### Piano-roll editing gestures

The roll is drawn live in the lane, and the larger editor is another view of
the same gestures, not a mode that makes a take editable. Double-clicking any
track opens it, even an empty or audio-only track; a double-click in empty
editor space creates its first MIDI take and note. Requiring an existing MIDI
take would make importing or recording a prerequisite for drawing one.

The settled divider position belongs to `TracksConfig`; only the pointer's
in-flight position belongs to the open editor. Closing the pane or reloading
must not discard a layout choice.

**Quantize has an interval of its own** (`TracksConfig::quantize`), which is
deliberately not `TracksConfig::grid`. The grid is what a take is read against;
a grid drawn every beat is still a grid somebody quantizes sixteenths to, and a
press whose interval could only be inferred from the drawn lines is a press
nobody can aim. It is asked in the same two modes the grid menu offers and the
same words: `quantize_grid` is an interval in seconds while the grid is clock
time, `quantize_note` a `NoteValue` while it is tempo-based, and either unset
follows the grid - which is what quantize did before there was anything else to
say. `components::QuantizeMenu` sets it and reuses the grid menu's layout, with
the mode not in force drawn and greyed rather than left out.

A `NoteValue` is a division of a whole note and a triplet flag; a triplet is two
thirds of the straight note it is named after, so three eighth-note triplets fill
one quarter-note beat. The tempo counts *quarter* notes whatever the time
signature says (`Tempo::beat` is what converts one into the note on the bottom),
so `Tempo::whole` is `240 / bpm` and does not read `unit` at all. A note value is
left exact rather than held to `MIN_GRID`: a sixty-fourth-note triplet at 400bpm
is shorter than the narrowest grid livemix draws, and rounding it would quantize
to something nobody asked for.

Note that `TracksConfig::grid` and `Tracks::quantize_step` are two different
questions - the spacing a note is placed against, and the interval quantize
rounds to - and a press called quantize reads the second.

The roll's brush draws one note per press, and one edit per gesture.
`Tracks::press_paint_note` works out the note the press landed on and keeps it
in `NotePaint`, `Tracks::paint_drag` stretches it to wherever the pointer has
reached, and `Tracks::drop_paint` is what writes it - so the press says where
the note starts, the release says how long it is, and the history gets one step
however far the drag wandered. Until the release the note is not on the take at
all: `Tracks::roll_of` draws it out of the gesture. The pitch is the press's and
the drag does not move it; a drag back past the press turns the note around, and
a drag that goes nowhere leaves the grid step a double-click would have left.
`Tracks::paint_note` is the double-click's way in and writes at once, since a
double-click has no release of its own left to wait for. The brush does not lay
a run of notes, which is what it did before.

Pointer cancellation and Escape abandon `note_paint` and remove its preview.
Neither writes an edit, and a later mouse-up cannot commit the cancelled note.
The two `abandons_a_painted_note` browser tests check the preview, stored notes
after reload, and a subsequent normal paint and undo.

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

### Splitting large modules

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
  independent of the component, not of each other**, and the accurate description is
  the one that says so rather than finding a number to put back. The answer
  differing is the information.

## Desktop integration

The tray, `livemix --install`, one instance per session, the D-Bus bindings all
three share, and starting with the session are in
**`.claude/rules/desktop-integration.md`**, which loads with `crates/systray`,
`crates/instance`, `crates/autostart`, `crates/browser` and
`crates/livemix/src/install.rs`.

## Network listeners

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

## Logging

`crates/livemix/src/logging.rs`. Every run writes a file, whatever the platform
and whether or not there is a terminal to print to — a desktop launch has none —
one file per run, with the last few pushed down beside it. `RUST_LOG` names
targets, and **a target named without a level is an *addition* to the default
rather than a replacement for it**.

**Keep recent log lines in memory for the UI.** The last `KEEP_LINES` lines are also
kept in memory by a `Layer` under that same filter, which the `Logs` window
reads: on Windows the file is a path nobody has seen, and over the network it is
on the wrong machine entirely. Same events and same filter, so the ring is the
file's tail rather than a second log, and `api::LogsResponse::missed` says how
much of the run has already rolled out of it.

**Retrieve logs by polling rather than broadcasting them** (`api::LogsRequest`, polled once a second by
the one window showing it), and not only because nobody is reading it most of the
time: **a broadcast log can feed itself**, since a failed send is something
livemix logs. A poll's own lines land in the ring for the *next* poll, which
happens because a timer said so.

There is one subscriber per process, so the ring is the process's — which is why
the browser suite installs `logging::collector()` beside its own formatter, and
what lets a test log a line and watch it arrive in the window.

## Avoid panics in production code

**No `unwrap`, no `expect`, and no panicking operation of any kind in code that
ships.** Not on the audio thread, not in the server, not in the browser, not in
a helper that only ever gets called from a place you have checked. This is a
ban, not a preference: a new one wants a reason written down and the reason has
to be better than "it cannot happen here".

The reason it is a ban rather than a style note is what a panic costs in each
of the three places livemix runs:

- **On the audio thread, a panic interrupts processing mid-cycle.** There is no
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

**Where a file's test code starts is a judgement, and it was wrong once.** The
scan used to stop at a file's first `#[cfg(test)]`, which is also how a
`#[cfg(test)] mod panic_ban;` declaration is spelled - so `crates/web`'s
`main.rs` was read as far as its twelfth line and no further, and the logger
panic the allow-list claims to cover was never actually seen. A gated `mod
name;` is a one-line statement about another file and no longer ends the scan.
Every allow-list entry is now also checked to still match a line the scan
found: an entry that stands for nothing means either the line went away or the
scan stopped reaching it, and the second reads exactly like a pass.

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

The sparse-comment policy applies to application code. The reusable `dsp`,
`midi` and `realtime` crates need documentation for every public item,
including its purpose and assumptions: their readers may not have the rest of
this repository. These crates may be edited; only the documentation standard
differs.

- Document types and functions rather than individual fields, variants or
  statements. The rare exceptions described in *Documentation style* still
  apply. Prefer a descriptive binding or helper function over an inline
  explanation of a step.
- Keep comments brief and use plain language. Give a type a paragraph when its
  purpose or constraints require one.
- Refer to functions by name rather than line number, which changes during
  unrelated edits. For structural counts, parse the source rather than relying
  on text matches: handle complete `#[cfg(test)]` items and nested SCSS
  `&-suffix` selectors.
- Use ASCII in comments and commit messages.
- Never delete a doctest while shortening documentation. Its fenced block is
  executable test coverage.
- Use `expect` rather than `allow` for dead-code allowances so an obsolete
  allowance produces a warning. An item used only by its own tests is an
  exception: `expect` would be unfulfilled in the test build. Such items,
  including `set_smoothing_nanos` in `gain_smoother.rs`, use `allow` with a
  reason.
- Do not use `unwrap`, `expect` or other panicking operations outside tests.
  Indexing, slicing and division by a configured count can also panic. See
  *Avoid panics in production code*.
- Prefer `ctx.link().callback(...)` over `Callback::from(...)`, and shorthand
  props such as `{onclick}` when the local name matches.
- A `thread_local!` declaration inside a generic function does not create a
  separate slot for each type. Referencing `T` fails to compile; omitting it
  creates one shared slot. Use a type-erased
  `HashMap<TypeId, Box<dyn Any>>` for per-type caches, as `web::ctx` does.
- Construct stable render data once and clone it in `view`. Meter frames and
  pointer events can render repeatedly. Examples include `strip::Presses` in
  `create`, meter classes, callbacks cached by matrix cell, and window keys
  cached by kind. See *Render-path performance*.
- Event messages identify the target and operation, not a value calculated
  from an earlier render: send `Msg::ToggleMute`, then read the current model
  in `update`, rather than sending `Msg::SetMute(!mute)`.
- `l10n.text` resolves once per language into `Inner::resolved` and returns an
  `AttrValue::clone`. `l10n.msg` runs Fluent formatting and allocates a
  `String` on every call because its arguments can vary. Avoid repeatedly
  formatting unchanged messages in `view`.

Layout and stylesheet conventions:

- Use `.fill` in a row layout. Its `flex: 1` has a zero flex basis, so placing
  it directly in a column such as `<menu-group>` can collapse a button's height
  to 25px while its siblings remain 32px. Use `block_row([...])` from
  `components::block` for joined blocks, or the appropriate `<row>` layout
  from `components::layout`.
- `<row>` and `<column>` provide flex layout with `gap: $padding`. Their
  complete modifier set is `.gap-sm`, `.gap-lg`, `.gap-none`, `.center`
  and `.wrap` (for rows). Other gaps, including `$padding-xxs` and
  `$text-gap-*`, use a scoped class override; do not add generic modifiers.
  Remove declarations and empty classes made redundant by the layout element.
- Keep routing matrices (`UI_COMPONENTS.md` §7), grid layouts, single-child
  `@include center`, fused `.segmented` controls, and classes that require
  their own display context outside this conversion. Settings page selectors
  share the `page-selector` visual mixin with tabs, but not the draggable
  `.tab` class.
- `@use` order in `style.scss` resolves equal-specificity rules. A component
  override may need an extra class: `_sessions` loads before `_context_menu`
  and therefore loses a tie.
- Add SCSS comments only for a non-obvious constraint or an effect elsewhere
  that would otherwise invite an incorrect change. Keep them on the relevant
  rule and within two or three lines.
- In strip menus, use `menu-item` rows built by `strip::MenuRow` to open
  views, including strip details, routing, rules, stored settings and connected
  endpoints. Keep polarity, trim, balance and tap-point editors as value-editing
  blocks with labels.

Assertions must be able to detect the fault they describe. For example,
`opacity` does not inherit, so a child's computed opacity does not reveal
fading on its parent. An uncolored session leaves `--port-*` properties unset
and cannot verify color propagation. A bare selector names an element, not a
role: `status .icon` does not match `<span role="status">`. A zero-count
assertion against an incorrect selector can pass while the defect remains.

Serialization conventions:

- Prefer explicit enums to sentinel values in application models.
- `musli` enums usually use `#[musli(Text, tag = "type")]` and an explicit
  `name = "..."` on each variant.
- Integer storage reserves `0` for unknown or unwritten values with safe
  behavior. `Kind` and `Insertion` decode it as `Unknown`, not their
  `#[default]` variants (`Kind::Mono` and `Insertion::PostFaderEffects`).
- `Direction` deliberately has no `Unknown`: input is 1 and output is 2.
  Its `from_column` fallback to `Direction::Input` is not a safe default and
  should be unreachable. A missing direction could turn an output into an
  input, so `ports.direction` must remain a `NOT NULL` column. For the same
  reason, `port_plugins.kind` remains a `TEXT` column read by the loader.
  MIDI support does have a safe default, off, and belongs in keyed
  configuration.

## Multi-session coordination

For coordinated work, use one lead in the main checkout and a separate worktree
for each worker under `.claude/worktrees/`. The workflow is documented in
`.claude/skills/livemix-team/` and invoked with `/livemix-team`.
Use `git worktree list` to inspect current worktrees and branches.

- Only the lead writes `AGENTS.md`, updates the Hermes kanban board
  (`hermes kanban`, board `livemix`), and merges into main. Worktree-isolated
  sessions cannot write or run Git operations in the shared checkout.
  Workers send proposed documentation and backlog updates to the lead.
- Assign each open card to its worker before work starts. Ownership follows
  the worker, not the branch. Read current branches from `git worktree list`
  rather than duplicating them on the board. A completed item's history may
  identify the branch and commit that landed.
- Coordinate a single writer at a time for
  `crates/web/src/components/tracks.rs` and
  `crates/web/locales/en-US.ftl`. In particular, `git commit -- <path>`
  commits the working-tree contents; it does not separate concurrent edits.
  Other files have no additional single-writer restriction.
- When test execution is authorized, the lead owns whole-project runs such as
  `cargo test --workspace` and unfiltered `cargo test -p e2e`. Shared target
  directories and locks make concurrent runs compete for resources. Workers
  use scoped checks such as `cargo test -p <crate> <filter>`,
  `cargo test -p web`, or filtered e2e runs for their assigned work.

These coordination rules apply when several sessions are working together.
They do not authorize builds or tests beyond the user's existing instructions.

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
  the same tests and all of them — so a separate `cargo test -p e2e` after it is
  a hundred seconds and a browser for nothing. Only `--lib` adds coverage.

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

- **Export `RUST_MIN_STACK=268435456` before the first `trunk build` or
  `cargo test -p e2e` in a fresh worktree.** Set it on the outer command, ahead
  of the build rather than after a crash; the `cargo build` trunk spawns
  inherits it. `e2e::dist` sets the same 268435456 as a floor for the
  `trunk build` it runs and leaves a larger value in the environment alone, so
  the suite is covered whether or not you remember — a build you run by hand is
  not. A cold build in a fresh worktree is where this bites, since the main
  checkout's target directory is already warm.
- **Two shapes of `SIGSEGV` show up under parallel load**, neither a code
  fault: rustc under `-j`, which `-j 4` gets through, and a rustc stack
  overflow, which the export above answers. **The hint rustc prints is not
  enough, and neither was the value that answered it last time**, which is why
  the floor is a fixed number and not something to work up to: a cold
  `cargo test -p e2e` on 2026-09-07 died with SIGSEGV at 16777216 inside the
  `trunk build` of `web` — the hint in *that* crash asked for 33554432 — and
  67108864 built it; a cold build on 2026-09-08 then died at 67108864, the hint
  there asked for 134217728, and that built it; a cold build in a fresh
  worktree that same day died at 134217728 in its turn, the hint there asked
  for 268435456, and that built it first try. A third shape used to: `e2e`'s
  own `trunk build` ran `--release`, and `wasm-opt` on that release wasm crashed
  under memory pressure — seen with swap exhausted (8Gi used, 21Mi free) at load
  16, with three sessions building concurrently. `e2e::dist` dropped `--release`
  (trunk only runs `wasm-opt` for a release build), which is the fix, not a
  workaround — the suite never needed the optimisation, only a working build.
  `trunk build --release` for an actual release (see below) can still hit this;
  retry it, and hold other builds off for that build specifically rather than
  serialising everything.
- **A stack `SIGSEGV` is only worth reporting with three facts: the exact
  command, the crate rustc died in, and the hint verbatim.** Without them the
  report says a cold build crashed at the floor and nothing more, which decides
  nothing: on 2026-09-08 two such reports asked for a fourth escalation, and two
  cold builds at that same floor on the merged code — at load 30 on 16 cores,
  which is the condition the crash wants — did not reproduce it, so the card
  closed with no change. The hint settles nothing on its own, since rustc always
  asks for exactly twice what failed; the crate is what says whether two crashes
  are one crash.
- **A `SIGSEGV` with no hint at all is a different animal, and is not evidence
  the floor is too low.** The hint is what identifies a stack overflow; without
  one, all that is known is that rustc took a signal. A cold
  `cargo test -p e2e` in a fresh worktree on 2026-09-08 died compiling
  `livemix` (lib) with `RUST_MIN_STACK=536870912` exported and printed only
  `error: rustc interrupted by SIGSEGV, printing backtrace` and the rustc
  command line — no `help: you can increase rustc's stack size` line anywhere.
  Under load that shape is likelier the `-j` crash above than a stack overflow,
  so **retry at the floor before proposing anything**, and say `no hint printed`
  where the three facts above want the hint. A raised floor that a retry would
  also have got past proves nothing, which is how the last escalation card
  closed with no change.
- The config database defaults to `<config_dir>/livemix.db`.

`--serve <dir>` serves the frontend from a directory and wins over the embedded
copy. It is a fact about how the process was started: nothing stores it and
`autostart_args` does not repeat it.

### Local release installation

There is no artefact and no publish step. A release is the three installs:

    trunk build --release && cargo install --path ./crates/livemix --features bundle && cargo install --path crates/cli

**Run it only when the user asks**, which they often will as "release it" after
a milestone rather than as part of finishing an item. The three run as they are
written, from a worktree as from the checkout.

The cli crate's binary is **`livemixctl`**, not `livemix-cli` — the name to
check for if you are confirming an install landed.

## Behavioral and processing-cycle tests

The user requested a test for each new behavior on 2026-09-06. Write coverage
at the layer where the behavior occurs, especially when failures are not visible
in the UI. Follow the execution restrictions elsewhere in this file.

Changes in `crates/livemix/src/mixer/` need processing-cycle coverage, not
only helper tests. Drive real cycles using `mixer/tests.rs` and the `Rig`
in `mixer/testing.rs`, then assert their output. Most browser fixtures use
`without_audio` and cannot detect incorrect buffer sums, note releases or
processing activity.

Test observable results, such as a required note release reaching its receiver
or a cycle skipping an inactive pass. Checking only a flag or helper return
value does not establish those results. Cover the difficult branch as well as
the common case.

If the available test setup cannot exercise a behavior, record the coverage gap
and required setup on the kanban board. `Setup::internal_audio` runs the real
mixer without hardware, but does not verify PipeWire scheduling or native
transport. Those require the opt-in real-daemon probes in
`audio/platform/pipewire/probe.rs`. The virtual-instrument probe requires a
daemon, but neither an audio device nor an ALSA sequencer.

## User-facing summaries

The user requested concise summaries on 2026-09-06. Lead with the result and
report the changes, relevant costs or limitations, and any decision needed.
Keep individual findings to one or two sentences.

Put detailed evidence, traces and technical rationale in the appropriate
project guidance, kanban card or commit message. State decisions for the user
explicitly. Keep worker reports detailed enough for the lead to review the
work and preserve its reasoning.

## Maintaining project guidance and the backlog

Only the lead writes `AGENTS.md` and updates the kanban board. Workers report
proposed text and the lead applies it to avoid concurrent edits.
TODO.md was retired on 2026-09-07 (`542d7598`). Track open work with
`hermes kanban`, board `livemix`.

Create a card and name its owner when work is assigned. Remove completed cards
promptly, including their scoping text; Git history records completed work.
Do not leave a completed item's body written as an outstanding task.

Check cards against the commits that actually landed. In this project's local
workflow, where commits are not pushed, `git log --oneline origin/main..main`
helps identify changes that the board may not yet reflect. Do not assume an
item is complete simply because it was assigned.

Keep settled rules, models and lasting rationale in `AGENTS.md`. Use the
kanban board for remaining actions, open questions and decisions needed from the
user. Each card should state the remaining action, scope and evidence needed
to proceed. Remove closed investigations, obsolete worker status, test totals
and repeated warnings. Keep unresolved choices separate from implementation
tasks, and move useful settled rationale here.

Two settled decisions remain relevant:

- The plugin rail uses spare strip height. The fader already has a preferred
  height; changing flex priorities to favor it was tried and reverted. The
  rail also provides the effect drop target and alignment across strip types.
- The user chose to leave build performance alone. Historical timing results
  do not authorize build-profile changes.

## Persisting window filters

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

## Ring-buffer endpoint lifetime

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

## MIDI strip readouts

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

## Strip-row alignment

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

## Configured strip capabilities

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

**Published signal activity is separate from configured UI capabilities.** The desk still works it out - `Processor::refresh_feeds`, out of
routes, chains and negotiated formats - and publishes it into `Port::carries`
and `Bus::carries`, where a window that wants to say what is *arriving* can read
it, and where it decides which passes the engine runs. It does not decide what a
strip offers. A control that comes and goes as sources are patched in and out is
the thing the greying was chosen to avoid, so answering the strip's question
from a live arrival would put back what this rule takes away.

**The Watch MIDI row is the one exception, and it is deliberate** (user
decision, 2026-09-08). A bus with MIDI support off is one that was not laid out
for messages rather than one that refuses them: `refresh_feeds` is never told
the flag, so such a bus merges whatever is routed into it and delivers it to
every destination with a message endpoint. Reading the flag in
`StripTarget::watchable` left that traffic with nothing to listen to it with, so
the row follows `Bus::carries.events` and appears when messages actually arrive.
The row therefore comes and goes with the routing, which the user accepted in
exchange for reaching the traffic. A watch already taken is let go of from the
traffic window's own list, so a row that goes away strands nothing. A port's
half of `watchable` still reads its own flag: a port diverges nowhere, because
its mask is the negotiated format and no MIDI channel is negotiated with the
flag off. Do not extend this to any other control.

## Meter bands follow configured capabilities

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

## Editable numeric readouts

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

**Use right-click to edit a mixer strip's numeric gain.**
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

**Do not add a permanent edit indicator to numeric readouts.** Answered by the user 2026-09-06 against giving typeable readings a
cue: the desk's standard is non-intrusive, and a mark on every readout is a
thing a person has to learn to ignore. The plate `@include reading` draws means
*a reading*, not *a reading you can type into* - `strip > column > readout`
uses it and can be edited through the context menu, and so does
`input.transport-clock`, which is why the two looking alike is correct rather
than the confusion it was once filed as. **Do not re-file the clock's dressing
as a defect**, and do not add a hover cue without asking again.

## Port-dialog capabilities

Audio layout and MIDI support are independent choices, settled by the user
2026-09-06. Every port can expose zero, one or two audio endpoints and one MIDI
endpoint. The audio layout picker stays available even without an audio source;
a setting that decides what can be connected cannot depend on something already
being connected.

The MIDI switch is `ConfigField::MidiEnabled`, not `Midi`: the latter only
controls the meter preference. An own-device node exposes the audio endpoints;
the MIDI endpoint remains on the mixer node. A stored device preference may stay
on while audio is None, so restoring audio also restores the device.

## Expander gate mode and knee behavior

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

## Independent audio and MIDI bus processing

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

**Use `carries` to determine which signal-processing passes are required.** `mix_buses` asks
`carries.audio` and `merge_buses` asks `carries.events`, and a bus that carries
both is visited by both. A bus that carries neither costs each pass what an idle
bus always cost.

**Effect tails can require audio processing after incoming signal activity stops.** Unrouting the last source from a bus with a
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

## Synthesizer audio and MIDI processing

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
endpoint - so the published capability is correct before anything is connected. An output port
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

**Derive synthesizer tail duration from active voices.** A tail is what a chain still owes from input it has already had, and a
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

## Bundled icons and flags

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

### Build paths in worktrees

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

- **A Linux cross-check is not a substitute for it, and cannot be made one.**
  `rustup target add x86_64-pc-windows-msvc` followed by
  `cargo check -p livemix --target x86_64-pc-windows-msvc` looks like it would
  type-check the WASAPI backend with no guest running, on the reasoning that
  `check` never links. It does not get that far. `sqll-sys` builds a bundled
  SQLite from C, so cargo runs its build script *for the target* and `cc-rs`
  stops at `failed to find tool "lib.exe"` — the MSVC archiver — before
  anything of livemix's own is looked at. Skipping the link does not help when
  a dependency has native C in it: that C still has to be compiled and archived
  for the target. Tried 2026-09-08, target added and all; nothing of the
  backend was reached. Getting past it means a full MSVC cross toolchain
  (`cargo-xwin` and the SDK headers it fetches), which is a bigger decision
  than the check is worth while the guest exists.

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

**Worktrees build into their own `target/`; do not set `CARGO_TARGET_DIR` to
another tree's target.** The one exception is e2e: its `e2e-dist`, session
records and `livemix-e2e.lock` all live under the target directory, and the
suite is defined as one runner per project across all its worktrees — so an
e2e run sets `CARGO_TARGET_DIR=/home/me/repo/livemix/target` explicitly.
Everything else (cargo check, lib tests, builds) uses the worktree's own
target; pointing it at the main checkout runs test executables built from
another tree's sources, which produced a runner selecting zero tests (the
executable lacked the new test) and a browser run reporting old frontend
behavior. Zero tests selected is never a pass — treat it as a stale-artifact
signal and rebuild in the tree being tested.

## Browser tests

The attention regressions accept `E2E_MOTION=normal` or `E2E_MOTION=reduce`
with Firefox. This sets the browser's actual media preference; tests pause its
native animations at known phases to measure visibility without timing sleeps.
Learning outlines remain visible throughout their pulse, focused faders retain
their outline, and the toolbar solo label stays opaque. Reduced motion keeps
these state indicators steady.

`crates/e2e` drives a real Firefox through geckodriver; everything about
running it is written down in this section.

`.plugin-param` rows use `display: contents` and cannot be clicked by WebDriver; target a child element instead.

### Incremental browser-test runs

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

**A waiting runner says so every 30s and gives up after `--lock-wait`, 300s by
default; zero waits for ever.** The wait is not the outermost deadline — every
test command is wrapped in `timeout`, which sends SIGTERM once its budget is
gone. A runner that blocked silently in the kernel until that landed died as
`cargo: signal 15`, naming neither the lock nor the peer it was waiting for,
and reading like a crash rather than a queue.

**The default does not sit out a whole peer suite, and no default could.**
Measured on 2026-09-08 on 16 cores: the whole suite is 572s, and `tracks::`
alone held the lock for 241s on a quiet machine and 324s on a busy one.
Against a 600s outer bound the arithmetic does not close — sitting out a peer's
whole suite would leave under half a minute to build and run in. **And a
`--lock-wait` raised to the outer bound is worse than no wait at all**: SIGTERM
lands at the same moment, so the runner is killed mid-wait and says nothing,
which is the `cargo: signal 15` this mechanism exists to remove. The 300s
default is a ceiling on wasted waiting, not a promise of getting the lock.

**So a contended runner is expected to give up having run nothing.** That is a
queue reporting itself, not a fault, and the answer is to let the peer finish
and start again — or to narrow the ask, since a module or `--last-session`
needs far less budget after the wait than the whole suite does. Raising
`--lock-wait` helps only where the outer `timeout` is raised with it *and*
there is still room to run afterwards; inside a 600s bound there usually is
not.

**Every run writes down what passed and what did not, and `--last-session`
re-runs only what is left.** This is the way to run it once a change is in:
the suite is 449 tests, and at the length measured above it does not fit the
600s a test command is usually given — while a fix usually wants the six tests
it broke rather than all of them.

**One sentence carries that figure, and a test keeps it honest.**
`cargo test -p e2e --lib` counts the names in `tests/e2e/main.rs`'s `harness!`
block and fails when the count above has drifted a tenth from them; the module
is `documented_size` in `crates/e2e/src/lib_tests.rs`. It rotted before — this
file said 273 tests where the suite had reached 445, and four minutes where the
run had already more than doubled it; the `--lock-wait` arithmetic above was
argued from the stale pair. A tenth rather than an exact match because a suite
that grows by a test at a time would otherwise put every branch through this
one line for nothing anybody reads differently.

**How long the suite takes is stated once — with the date and the core count,
beside the `--lock-wait` arithmetic above — and nothing guards it.** No test
can time a run it is not part of, and one that tried would be the slowest thing
in the repository and still wrong on the next machine. So the duration is a
measurement with its conditions attached rather than a fact, and whoever
re-measures the count re-measures it in the same sitting and says what the
machine was.

```text
cargo test -p e2e                          # everything, and write a session
cargo test -p e2e -- --last-session        # only what the last run left
cargo test -p e2e -- --session <name>      # only what that run left
cargo test -p e2e -- --last-session --list # what it would run
E2E_SHOTS=1 cargo test -p e2e -- faders::  # and keep what it saw
```

**Treat `E2E_SHOTS` as a directory even when its value resembles a flag**, so a relative one is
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

**A failure keeps the message it failed with**, under `message` beside its
outcome, and picking the session up prints it above the re-run. Without it the
only copy of a flake's error was the terminal of the run that produced it, which
has usually scrolled away or been closed by the time the session is read. A
session written before this reads as it always did: the field is absent for
anything that did not fail, and absent throughout an older file.

**Every test that ran keeps how long it took**, under `seconds` beside its
outcome, and the pick-up prints it for the failures it re-runs — *failed there
after 12.3s*. That is what tells a test that was cut off at `--timeout` from one
that was stuck, without re-running it to find out. Absent for a test that was
never reached, and absent throughout an older file.

**It is wall clock, and the suite runs on one thread**, so at `--parallel 2`
each reading covers whatever its sibling was doing beside it. How much that
costs depends on what the sibling wants: measured on 2026-09-08, `help::` reads
1.09x its own `--parallel 1` figures while the run's wall clock falls to 0.61x,
where a module that restarts a server mid-test goes to about 1.8x. **Read
readings against others from the same run**, never against a remembered number
or a run at a different `--parallel`.

**Beside `--list` that commentary goes to stderr instead**, so the pick-up line
and the failure messages are still read by whoever is watching while stdout
stays nothing but `name: test` lines. A listing is somebody's input — the point
of `--last-session --list` is to be fed to something — and prose interleaved
into it is not parseable.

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
  to answer in; past that the suite fails it naming `--timeout` and the last
  thing the test asked to wait for, and moves on — a test that will not finish
  should not keep a browser away from the tests behind it.
- **`--timeout` is the only cap on a test**, so raising it raises the whole of
  it and `--timeout 0` really does wait for ever. There was a second cap of its
  own inside `drive_one` for a while, also 30s, which meant a run raising
  `--timeout` to tell a slow test from a stuck one was still cut off at 30
  seconds — by a different message, from the cap it had not been told about.
  Read a drop against what the run asked for, not against the default.
- **A test cut off at `--timeout` was not necessarily stuck.** The cap is room
  rather than a measurement: most tests wait on observations with deadlines of
  their own and cannot come near it, but the longest test in a module can.
  Measured on 2026-09-08, `keyboard::virtual_instrument_reaches_a_regular_input_without_hardware`
  ran 26.2s on a quiet machine and 30.3s on a loaded one against a cap of 30,
  and was dropped about one run in eight — for being long, not stuck. Twelve
  runs of the module at `--timeout 120` under load of 18 to 43 dropped nothing
  at all. So read a 30s drop as slow first, and read the wait it names for where
  the time went. It has since been split in two, 14.3s and 14.8s.
- **Waiting for a MIDI meter to read zero costs 4.9 seconds, and that is most of
  what those two tests are.** The meter is a peak meter with a 300ms release
  (`RELEASE_NANOS`) and its travel is a dB scale floored at silence
  (`SILENCE`, 6.31e-8, which is `dsp::SILENCE_DB`), so `data-level` reaches 0
  only once the level has fallen the whole way to the floor rather than merely
  out of sight. `mixer::event_velocity` maps both note-on and note-off velocity
  to `((velocity & 0x7f) + 1) / 128`, preserving a visible reading at zero
  velocity. From velocity 100 that is `0.3 * ln((101/128) / 6.31e-8)` =
  **4.90s**, and it was measured at 4.51s, 5.00s, 4.51s and 5.02s. Timing every
  step of `keyboard::reading` on 2026-09-08: the two text readings answer in
  0.01s each and the meter answers in 4.5 to 5.0s, twice per test, which is 9.5s
  of a 14s test. Nothing else in either test costs more than a tenth of a
  second, and `-j 1` reads the same as `-j 2`, so it is not contention.
  **The default observation cap is 5s**, so each of those waits was passing with
  about two percent to spare and would go red under any load that slowed it —
  `wait_until_within` now gives that one observation 15s. If a test waits for a
  meter to fall, give it a deadline that knows how long falling takes.
- **Before waiting on anything with an envelope, work out how long it takes and
  size the deadline off that.** The default observation cap is 5s and it is not
  a measurement of anything; a wait whose natural length lands near it is a race
  rather than a test. The length is arithmetic: for a peak meter it is
  `RELEASE_NANOS * ln(start / SILENCE)`, with `start = 101/128` for a MIDI note
  at velocity 100, giving 4.90s. Where that comes within about twice the cap,
  say the deadline with `wait_until_within` and give it roughly three times
  the computed length.
  **This is deadline sizing and nothing else** — an assertion that waits for
  silence should keep waiting for silence.
  Three things tell a wait that needs this from one that does not, and the whole
  suite was swept on 2026-09-08 with only `keyboard::reading` needing it:
  - **A rise is not a fall.** Attack is immediate and release is not, so
    `wait_until` on a level *becoming* non-zero is already fast — `help.rs`
    waiting for a note to arrive on a MIDI meter, and `midi.rs` waiting for a
    hit meter to read a velocity, both answer at once.
  - **A fed meter has no ballistics.** `Meter::hold` places a reading handed in
    from outside directly on the travel, because whoever feeds it redraws only
    while its own window is open. `midi-hit` is a `LineMeter` fed `touched`, so
    its level is zero the moment the touch window closes rather than decaying
    to zero after it — which is why asserting the level right after waiting for
    the light to go out is sound and not a race.
  - **A value is not a level.** Fader trim fills, ratio sliders and the rest read
    a control's value and follow it in one frame; only something with
    attack/release ballistics behind it is slow.
- **Ask the session how long a test took; do not time it off the log.** That
  26.2s was first reported as 12.0s, from a script bracketing the log's last
  `Listening on` against its `Shutting down`. A test that restarts its server
  says `Listening on` twice, so the bracket timed only the part after the
  restart and hid half the test — the half that made it the outlier. Sessions
  carry `seconds` per test since `e2958e7f`, and the pick-up prints it above a
  re-run; read that instead of inventing a bracket.
- **An interrupted run is not a pass**, however many tests passed inside it. The
  exit code says so and the session says so, because a suite that reports green
  on a run that stopped early is the erosion this file exists to catch.

Filters still apply, so `--last-session mixer::` is what is left of the mixer
tests. A run picking up a session writes a session of its own, so fix, re-run,
fix again narrows each time.
The runner prints the `--last-session` command itself when a run leaves
something behind.

**A page that mounts nothing is a browser out of room, and the browser is
replaced every twenty tests to stop it.** One `tracks::` test per full run used
to drop with *nothing has claimed the page yet, 0 element(s) are mounted under
the body*, and pass on a solo re-run, the name varying each time. None of the
obvious readings survived measurement, and each is worth not re-testing:

- **The 15s budget is not too short.** A load that works is 0.4s to 1.7s. The
  failure is 15s+, which is a different thing happening, not that distribution's
  tail.
- **The bytes arrive.** At the moment of the timeout the document is `complete`
  after a few ms and the whole bundle has been fetched, status 200, all
  76,762,712 bytes of it, in about 200ms. `serve_dir` is answering fine.
- **Nothing is thrown.** With the error watcher armed *before* the wait there is
  no uncaught error, no unhandled rejection and no `console.error`. The failure
  is inside the module script's top-level await, where none of those can see it.
- **Going to the page again does not clear it.** A retry was written on that
  assumption and the second attempt failed identically; the code is gone.

What is actually happening is that `WebAssembly.compile` answers `InternalError:
out of memory`, so `init` never finishes and Yew never mounts. An *empty* module
still compiles at that moment, so the process is not at its ceiling outright -
it is the one large allocation failing against a heap that has no room left for
it. The room goes because a browser is reused between tests and every test
navigates it to a fresh port, leaving the pages behind it in session history,
each holding its own copy of an unoptimised bundle. Measured, the drops came at
34, 37 and 40 navigations at `--parallel 2`, and at 50 with a single browser -
halving how many browsers are alive at once did not prevent it, which is what
says the accumulation is per browser rather than machine-wide.

So `BROWSER_LIFE` in `harness.rs` retires a browser after twenty tests, clear of
the shallowest drop measured, for one browser start per twenty tests. A run that
still shows this shape has found something new: the message carries
`readyState`, whether the bundle's exports arrived, whether an empty module will
compile, `history.length`, and how long the wasm took to fetch, which between
them separate every reading listed above.

**It takes a long run to get there, which is what says when it is *not* this.**
History climbs by roughly one entry per test, so at `--parallel 2` a browser
reaches about half the run. A filtered run of a dozen tests gives each browser
six or seven navigations and never comes near thirty, so a drop in one of those
is something else however much it looks the part - and a drop of this shape
before the retirement landed was only ever this bug if it came from a full run.
Read `history.length` in the message before attributing it.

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
and typing keys, checking note-off and decay.
`keyboard::the_instruments_channel_outlives_a_restart_and_still_plays` makes the
same arrangement, restarts the server under it, and asserts that neither the
device nor the channel nor the rule joining them is recreated and that distinct
notes still reach the meter afterwards. They were one test until 2026-09-08 and
share the arrangement through `a_regular_input_playing_the_instrument`; each
plays its own pitches, so neither can pass on a reading the other caused. The
single test and the older input-routing regression passed on Chromium on
2026-09-07. Firefox crashed in its graphics process before returning a test
result; that run is not a pass.

**`data-page` says a mix view is showing.** It is claimed by a mix view that
has rendered everything it has, held for as long as that view is alive, and
dropped with it; the attribute goes when the last holder does. So
`wait_page("page-mix")` — which is what all 367 of its call sites ask for —
means the surface is up *now*.

It did not always. Until 2026-09-08 one call set the attribute on render and
nothing ever cleared it, so it survived the last mix window being closed and
stood while no mix view was open at all. That cost a card:
`keyboard::the_instruments_channel_outlives_a_restart_and_still_plays` reads a
channel's rules, which leaves the rules and config windows open and no mix
window, and the page went on saying `page-mix` from earlier — so nothing looked
wrong until a reload started a fresh document, restored exactly the same two
windows, and had nothing left to publish the marker. **The reload was faithful
and there was no mounting bug**: the same windows come back, the toolbar
renders, nothing throws, and `ready` is true — the WindowManager only draws at
all once it is. It was reported as a product bug on the strength of failing
10/10, which proved the test's precondition false 10 times rather than the
product broken once. Confirm what a marker *means* before reading a failure to
publish it as a failure to work.

That test still opens the mixers before it reloads, and still should: the
marker now tells the truth, and the truth is that a page with no mix view has
no `page-mix` to wait for.

**Distinguish MIDI-only channels from channels with no signal.** `!audio` used to mean *this is a
channel of notes*; since `bb82db14` it also means *nothing reaches this yet*, and
code that conflated them drew a MIDI voice readout on an unassigned DCA. Reach
for `notes_only` (`carries.events && !audio`) where the question is really "is
this a channel of notes". And split a setting from a measurement: a **level**
greys with its fader, a **peak** greys wherever there is no signal to measure.

## Browser-test concurrency limitations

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

- **Do not use browser-test results as evidence of concurrency correctness.** It is
  evidence about markup and about arithmetic, not about concurrency.
- **A request that reads mutable desk state is a request that may read it from
  before the edit it followed.** Put what the answer is *about* into the
  question, as `api::SnippetPeaksRequest` carries the stretch it wants drawn.
  Then the answer cannot be about a moment.
- Factoring a handler arm into a plain `async fn` is what lets a test state this
  without needing the race; see `web::snippet_peaks` and its test.

## Choosing meaningful test tolerances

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

## Testing optimized paths and fallbacks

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

## Measure before making large changes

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

## Actionable test diagnostics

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

## Tests that fail only in parallel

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

## Regression-testing pitfalls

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
  "zero-only" names are valid absence checks whose positive half is asserted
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

## Cancellation and task completion

`JoinHandle::abort` requests cancellation; it does not wait for it. Anything the
task holds — a bound socket above all — comes back when the task actually
stops, not when `abort` returns. Binding a replacement into that gap is a race,
and it looks like the resource being spuriously unavailable. Await the handle
when what it holds is what you are about to take.

## Memory allocation and retention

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

## Cache storage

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

**The base schema is always complete.** `0000-00-00-00-initial.sql` defines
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


# Additional engineering notes

These notes overlap with earlier sections. One incorrect claim has been removed:
livemix is not limited to publishing a single node. As described in *Separate
PipeWire device nodes*, `Bridge::open_device` creates a port's own `client-node`.
The restriction on separate MIDI-port quanta comes from media-class policy,
not the node architecture.

A live mixing desk: a PipeWire client that draws itself in a browser.

**This file is where a decision is written down**; the kanban board (`hermes
kanban`, board `livemix`) is what is still to be done, still a question, or
still the user's to settle. Read this one for why something is the way it is,
and the board for what to pick up.

## Moving and removing worktrees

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

### Misleading Git status during worktree moves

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

## Comment scope and rationale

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

## Verify claims in comments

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

### Validation after a rebase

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

### Validating regression tests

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

### Stylesheet validation limits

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

**Keep the stylesheet-audit allowance list small.** It holds two kinds of entry - a
test hook, and an element's only class - and it is useful only while it stays
short. Adding to it is the last resort, after a rule and after deletion. Note
the kind that bites: **a class with no rule can still be doing work as a
selector**, which is why `transfer-level` was deleted as dead and then put back
once `dynamics.rs`'s own selector was found reading it. Ask whether a test reads
it, not only whether a rule styles it.

The scan still cannot prove that a selector matches the live DOM, including a
`:has()` reaching through a portal. It recognizes simple generated class
templates, not arbitrary runtime construction. Those cases need DOM assertions.

### Verify stylesheet usage before removing rules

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
  describes a plurality that no longer exists. See "Consistent routing and patchbay matrices",
  which is the section that explains what did.
- `.matrix-end` — **the one that really was dead.** Three sites, no `.rs`
  setter, no e2e selector, orphaned since the fold.

So: **grep for a `.rs` setter and an e2e selector before believing any of it.**
Three live rules and one dead one all wore the same word.

## Scope of the audio indexing audit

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

## Keep model locks off the audio thread

This shapes the whole control path and is the constraint behind most of its
apparent indirection.

- The processing cycle copies incoming messages without taking locks: it copies into `mixer::Ear` and
  returns.
- `audio::control::deliver_controllers` interprets them between cycles, where it can
  read the model — which mappings answer to a message, what a control is worth,
  whether a learn is armed.
- Levels reach a browser the same way: the cycle writes a lock-free cell
  (`mixer::strip`), and `GainSampler` publishes it.

Anything that moves a decision into the cycle is a priority inversion waiting
for a busy desk.

## Lock ordering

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

## MIDI traffic monitoring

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

## MIDI mapping targets and UI integration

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
- **Address a crossing by its endpoints rather than a generated link ID.** A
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

### Shared crossing and channel-map operations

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

**A MIDI mapping cannot open a rules window to edit a broader rule.** A
crossing held by a rule *wider than itself* is not unticked; the matrix takes it
to the rules window, opened on the rule that answers for it. A mapping has no
window to open, so a mapping aimed at such a crossing does nothing at all.
`write_route` answers with the rule to *show* rather than with a change made, and
the caller decides. **This is a non-behaviour, not a bug** — if it should do
something, the answer is probably that it narrows the rule rather than presses
the crossing, which is a decision rather than an implementation.

### MIDI mapping ranges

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
- **The range strip is read-only until editing is activated.** It lies along a fader, so one
  that answered the wheel on the way past would turn a scroll over a mixer into a
  range nobody meant to change. *Edit range* on the control's menu hands it over.
- **It draws nothing where nothing is mapped**, which is what makes it affordable
  on every fader, knob and plugin parameter on the desk. That cheap half is the
  one that silently stops being true, so there is a browser test on both halves.

### Shared MIDI-window styles

A `.midi-control` class already belonged to the traffic window, which is why the
mapping row's name and address are `.midi-subject-name` /
`.midi-subject-address`. Worth checking before naming anything `.midi-*`.

**A mapping stores `enabled` as `enabled`.** It used to be written inverted, as
`muted`, so that a row from before the switch existed would read as a mapping
that works rather than one gone silent; the version went to 4 and the inversion
went with it. There is one representation, so callers do not need to translate between them.

## Manual-content test requirements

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
  pages moves that test with it, and so does adding or removing one *within* a
  page: it and `control_surface_help_is_reached_from_the_rail_links_and_search`
  both reach a page by pressing the mixer page's links by position, so a link
  inserted above the one they want sends them somewhere else. `20-mixer.md`
  carries one link to `midi`, in **Audio and MIDI**; it used to carry a second
  above the first heading, restating the same audio-channels/MIDI-support
  sentence, and removing that duplicate moved both tests' indices.

## Controllers, protocols, and associated ports

**This retired three whole layers, so anything written before it that mentions
an ear's own port, a device row, a `control` flag on a port, or a `Connection`
is wrong. It has since been turned round once more:** `api::Controller` no
longer carries `control`/`mouth` at all - a port carries `controllers`, and
every question that used to be a scan over every controller asking *"is this
port one of yours?"* is a field read on the port.

**A port may be associated with multiple controllers.** It was written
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

Each controller has one protocol even when a port's `controllers` list names
several controllers. Each reads the port in its own protocol. The retired
`Connection` type is not needed to represent those joins.

**A controller's ports are ordinary ports, and the routing window treats them so.**
For an unsubscribed controller, `reconcile_controller_ports` supplies a missing
input and, when `feedback` is on, a missing output. Subscription and feedback-off
retire only automatically managed ports; explicitly written joins remain.
In the matrix they are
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
  runs the other way, and `api::Port::controllers` is the list. The raw window's
  `controller` row is writable through `set_port_config`.
- **An explicit write owns the entire join list**, including a write of the
  same list. The stored `controller-managed` key records whether reconcile
  created the row and still manages it. A controller-row write clears that
  marker; a client cannot set the marker itself. A missing marker defaults to
  false, preserving an existing join whose author is unknown as explicit.
- **Reconcile manages only its own rows.** It creates missing ports as above
  and names, colours and retires only managed ports. Explicit joins take
  precedence over subscription and feedback settings. Controller removal also
  retires only managed ports, leaving explicit joins available if the same
  controller is added again. Ownership persists across reloads.
  - **Write an empty controller list as `[]`.** Omitting its stored value would
    leave the previous join in the database and restore it on reload.
  - `a_raw_controller_join_survives_reconcile` covers explicit writes and
    automatic retirement in the same pass;
    `raw_controller_joins_keep_their_authorship_after_restart` covers stored
    ownership, multiple controllers and clearing a join.
    `a_stale_row_cannot_take_a_controllers_ports_away` still guards a different
    operation: updating the controller's own settings must not replace its
    existing ports with a second pair.
  - `retire_port` is `remove_port` with origin `ChannelId::NONE`, so a
    desk-initiated removal reaches **everybody including the client that
    pressed**. `remove_port` excludes the asker, which is right for a removal
    the asker performed and wrong for one the desk decided.
- **`MidiMapping` and `Subscription::local` name a `ControllerId`**, not a port.
  A controller is the mapping namespace, so controller 7 on one desk cannot
  collide with controller 7 on another. A controller taken up over a link needs
  no local port, though an explicit local join may remain.
- `SharedState::on_midi_message(port, data)` notes the traffic against the port
  and then fans out to `on_controller_message(controller, data)` for every
  controller that owns it. Peer traffic addresses the controller directly,
  without requiring a local port.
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
  are no join or detach controls on that page; explicit joins are edited in a
  port's raw controller row.
- **A controller's own menu is where its ports are reached**, and the two rows
  `ControllerMenu` ends with are the only way to what either port has stored.
  Every other port on the desk opens its stored rows from its strip's menu;
  `controllers::owned_ports` keeps a controller's ports out of the mixer, so
  neither of them has a strip. `ConfigField::Controller` is a row those ports
  really have — `controllers_config` writes it exactly where a port has
  controllers, and `Port::set_config` takes it back — and until the menu grew
  the rows it was stored, drawn, writable and reachable from nowhere. A
  controller taken up over a link normally has no local ports. The menu offers
  a raw row for each direction that has a joined port, including an explicit
  join retained after subscription.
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

## Tables and add/remove controls

Three rules that hold everywhere, not only where they were last applied:

- **Use `.data-table` for read-only name/value tables** — a column of names beside a column of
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
  offers only while narrowed); a chip uses the same color as the item it
  names is drawn with everywhere else. `Banner` is `Note`'s louder twin - same
  parts, `.banner.banner-warning`, said before the fields it is about rather
  than beside one.
- **Use a `+` placeholder at the insertion location for add controls.** Never a
  button labelled "+ Add" in a heading. At the foot of a table that is
  `.entity-ghost`; in a matrix it is a **ghost line in the grid**
  (`.matrix-ghost`) on the axis this desk owns — both axes of the routing
  matrix, and **the column axis only** in the patchbay, where the rows are
  somebody else's hardware. Where more than one kind of thing can be made, the
  press opens a **menu** rather than growing into a row of buttons
  (`Routing::add_menu`, `GraphLinks::add_menu`).
- **Destructive actions use `<Confirm>`**, which says what the act
  *costs* rather than asking whether you are sure, and opens against the button
  that armed it.
- **A new entity with a colour gets one from `Style::seeded`** — a random hue at
  the one saturation and lightness the desk draws every colour it chooses at,
  stepped by the golden angle so a run of them reads as a set. One rule, in
  `api`: a port takes it off its identifier in `SharedState::add_port`, a
  controller off its own in `controllers::add`, and the four channels a fresh
  desk ships with are seeds 0 to 3 (`config::CHANNELS`).

## Routing filter groups and overlap

Each side of the bar carries three runs: **who made the end** (`RoutingOrigin` -
internal or external), **what it carries** (`RoutingSignal`), and **what kind of
thing it is** (`RoutingKind`). They are separate runs because they are separate
questions, and a person reaches for them at different times.

**Use `api::is_synthetic` to classify internal nodes.** It lives beside
`SYNTHETIC_BIT` and `REMOTE_BIT` in `api`, because the two constants partition
one id space and the surface and the daemon must not spell that bit test twice;
`network::remote` imports it rather than keeping its own.

**Internal and external mean *livemix made this*, not *this is not hardware*.**
Another program's softsynth is external alongside a USB keyboard. That line is a
fact livemix sets when it publishes a node, where the other would be a guess off
a port's properties - and a filter that guesses is a filter that is sometimes
wrong about your own gear.

**Show when origin and kind filters overlap.** Every kind but *Devices* is livemix's own, so turning *external*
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

## Consistent routing and patchbay matrices

The routing matrix and the patchbay are the same grid with different meanings in
the cells, and the user's rule for them is that they stay that way: *"It is very
important that the matrices are styled similarly and uses the same classes even
though they offer slightly different functionality."* Three things follow, and
each of them was two answers before.

- **Filtering is per axis; clicking a header filters that header's axis.** `RoutingFilter` is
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
  - **Every strip carries the pair** — `routes-in` and `routes-out`, using the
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
- **Place expand controls in a separate band aligned with matrix cells** (`.matrix-acts`, `.matrix-acts-col` turned): the column between the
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
    *open*, and a disabled button with the close icon suggests a way back that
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

## Stored settings and serialization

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

- **Preserve stored keys when renaming UI concepts.** The bar along the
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
  structurally would duplicate the same information.

## Build and validation tools

This repository has no CI, Git hooks, `justfile`, `Makefile` or pre-commit
configuration. Commits are not pushed. `crates/tools` generates code; it does
not automatically validate changes. Validation commands such as `cargo fmt`,
`cargo check`, `cargo test` and the SCSS compiler run only when explicitly
invoked. Follow the user's restrictions on running them.

`cargo clippy` is not part of the validation workflow. A
`[workspace.lints.clippy]` entry therefore does not enforce a rule here:
rustc accepts and ignores `clippy::` tool lints during `check`, `build`
and `test`. For example, adding `unwrap_used = "deny"` alone would not
prevent panicking calls.

Use tests for automated repository-rule checks.
`l10n::tests::every_key_is_one_something_asks_for` scans the crate's `src`
and asserts properties of those sources. A source-scanning test also needs a
guard against an empty or incomplete scan, such as its `assert!(count > 100)`.
Otherwise a broken scan can make every check pass without examining anything.

`crates/sweep` provides the shared class and localization scans. It is a
dev-dependency of `crates/web` and is also called by `tools` as
`check-classes` and `check-l10n`. Scan guards live in the shared crate so
both callers use them. Keeping this code separate from `tools` allows
`cargo test -p web` to run without a WASM target or the additional
`reqwest` and `image` dependencies.

## Testing

For suspected livemix lib flakes, run `scripts/repeat-livemix-lib.sh 60`.
It repeats only `cargo test -p livemix --lib`, with normal test parallelism,
and stops on the first failure, printing its output and retaining each run's
log in the reported temporary directory. The default is 10 runs; add
`-- history` to narrow the harness to a test-name filter. Cargo reuses its
build artifacts between runs. The runner defaults `RUST_MIN_STACK` to
`536870912` unless it is already set. This is an explicit flake probe, not
part of the workspace sweep. Check the runner itself without building Rust
with `python3 scripts/test_repeat_livemix_lib.py`.

When test execution is authorized and other sessions are working, run only
suites covering the current change. Sessions share target directories and build
locks, so broad runs delay other work. Use `cargo test -p <crate> <filter>`
or `cargo test -p e2e -- <name>`. After fixing browser-test failures, use
`cargo test -p e2e -- --last-session` to run the cases left by the previous
run.

The coordinating session owns `cargo test --workspace` and unfiltered e2e
runs, and schedules them when work is complete and the tree is quiet.
The e2e suite requires a Trunk-built `crates/web/dist`. When a full sweep is
requested, the complete pair of commands is
`cargo test --workspace -j 4 --no-fail-fast && cargo test -p e2e --lib`.

- Do not repeat a passing targeted suite without a relevant change or
  unresolved concern.
- Check `git status` before investigating an unexpected build failure.
  Another session may be editing a dependency; coordinate with its owner
  rather than working around an incomplete change.
- Default e2e fixtures do not process signals. Use `Setup::internal_audio`
  for internal signal delivery and native-backend probes for transport and
  scheduling. Browser checks alone previously missed broken MIDI input.
- Use `Setup::graph`, `Setup::timings`, `Setup::midi`, `Setup::mapped`
  and `Session::send_midi` to arrange conditions that browser interactions
  cannot provide. The last can inject MIDI during a run. To test meter levels,
  run the internal engine and play through the UI into the browser-created port.
- A crash during startup can appear only as a timeout in `e2e/src/lib.rs`:
  application restoration can fail before its watcher can report the cause.
  Preserve the explanatory comment about this diagnostic limitation.
- The DSP chart requires the `timings` fixture and a sufficiently wide dock.
  Verify it is rendered before asserting its behavior.
- Passing tests do not establish that coverage was preserved. Explain removed
  assertions, weaker fixtures or added `#[ignore]` attributes in the change.
- `cargo test -p web` includes the localization scan. Invalid or unused keys
  fail it. It also enforces UI prose rules, including rejecting em dashes used
  to join clauses.

## Do not run livemix instances

Do not launch livemix to reproduce an issue, including with a temporary database
or alternate port. Exercise the behavior through a test. Small probes of
platform behavior are allowed; for example, using two `TcpListener` instances
to check socket behavior does not require starting the mixer.
