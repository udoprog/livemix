# TODO

The list of what to do next. **The rules for how to work are in `AGENTS.md`**
and are not repeated here; several that used to sit at the top of this file were
moved into it on 2026-09-02, because a rule that outlives every item on a list
does not belong on the list.

Implement these one by one, and where applicable add a test - especially e2e
tests. When done, run the targeted tests, and when they pass commit with a
simple message saying what was added. Once an item is done and committed (or
rejected by you) it is **pruned**, not ticked: the record of what landed is `git
log`, and a list that keeps everything stops being a list of what to do next.

Do not stash to investigate whether something has changed; assume the user has
edited it in place.

**If you discover an improvement while working on an item, write it down here**
under *New tasks* rather than doing it. That is what keeps an item from growing
until nobody can review it.

**What has been decided is in `AGENTS.md`, not here.** Everything this file used
to keep under *Decisions kept* has moved there, into the section each belongs
to - the frame rules with the view, the panic exceptions with the ban, the
controller model with the controller. This file holds what is still to do, what
is still a question, and what is the user's to settle.

**Ownership is by worker**, and how the team is arranged is in
`.claude/skills/livemix-team/` - run `/livemix-team`. Each open item names the
worker that owns it; claim an unowned one by naming yourself on it first. Only
the lead writes this file and `AGENTS.md`, and only the lead merges to main.

## Work items

**Checklists, so an unfinished one is visible at a glance.** Tick a box as it
lands and prune the whole item once every box is ticked - what landed is `git
log`. A group is a heading, not an owner; claim an item by naming yourself on
it.

**An item is written down when it is dispatched, not when it lands.** A worker
that is running owns an item here with its name on it, so what is in flight is
readable off this file rather than out of the lead's head. See *The lead keeps
this file current* in `AGENTS.md`.

### Carrying MIDI everywhere

**The user's principle, given 2026-09-06**: every channel should carry MIDI if
it is given it. Today you turn on the Virtual Instrument, open Routing, and the
cell against `main` is greyed out - because `main` was made as audio and livemix
only joins two ends carrying the same kind of signal.

**The constraint over all of it, also the user's**: a sampled audio sweep and a
MIDI propagation are two distinct processing steps and stay that way. Neither is
forced into the other's shape. See *A bus is not a signal kind* in `AGENTS.md`.

- [x] **The engine.** Landed 2026-09-06 (`aaaf4097`, `e7541977`): a bus is two
  accumulators gated on what reaches it, not one kind chosen when it was made.
- [x] **The permission surface.** Landed 2026-09-06 (`a12d8ec5`): a crossing is
  relaxed where either end is a bus, and refused where neither is.
- [x] **Output ports** - **not needed**, and the reason is the rule above. Under
  it no port ever carries two kinds: the bus is the adapter, taking either
  signal from a source and handing each destination the half that
  destination's wire is. `what_a_bus_merges_is_not_what_it_sums` pins exactly
  that - a bus fed a microphone and a keyboard publishes samples on the audio
  output and messages on the MIDI one. A single physical output carrying both
  would still want the `.first()` work in *New tasks*, but nothing the user
  asked for needs it.
- [ ] **The traffic view watches any channel.** Phase 2, not dispatched. Once
  `main` carries the keyboard, a person will open the traffic window on `main`.
  `MidiSubject` has only `Controller` and `Port`, and `MidiWatch::key` takes a
  `PortId` - and it is a **stored** key, so widening it has to answer for
  watches saved under the old shape. The tap belongs in the event pass, not the
  audio one.

- [x] **The virtual instrument's dead queue, and the MIDI strip's readouts.**
  Landed 2026-09-06 (`e8d3f393`, `fcc8cb04`). The queue: `Sender::has_reader`
  counts the `Arc`, and `virtual_note` re-mints on that as well as on the port
  changing, so a strike is never written into a ring nobody holds. The strip:
  `api::MeterMessage` packs a message's first three bytes into one more atomic
  beside the velocity, read back through the decoder the traffic window already
  uses.

  **The alignment was diagnosed wrong and the measurement corrected it.** Mute
  and solo are not pushed out of line by the missing readouts - they sit *above*
  them, and `Chain` growing is what moves them. Putting the readouts back left
  all 38px still there; drawing the `Analyze` row on a notes strip anyway makes
  the two mutes line up exactly. **The user's rule of 2026-09-06 already answers
  what to do** - what does not apply is disabled rather than absent - so the
  analyze press is drawn and disabled, and that belongs with `Carries` rather
  than here.

- [ ] **The instrument becomes a virtual external MIDI device.** Dispatched
  2026-09-06 on `virtual-instrument-as-device`. Reported by the user, who
  enabled the switch on a fresh build and found the instrument was **not offered
  as a device anywhere**.

  **The user settled the shape, and it is not the one designed the day before.**
  An input port is livemix's own routing *destination*, not a device, and
  **every device does not have one**: a piece of hardware appears in
  `graph_nodes`/`graph_ports` on its own, and a person makes an input channel
  and then names what feeds it - `AddDevice` in `midi_devices.rs`, which writes
  a `GraphLink` binding a `PortId` to a `Rule`. So **enabling publishes a
  device and nothing else**. The earlier design, which kept minting the port and
  wrote the rule beside it, is superseded; what follows replaces it.

  Publish a synthetic node and MIDI output port under a reserved `GlobalId` -
  `is_remote` is a bit test, so it wants an `is_synthetic` sibling - and
  partition the instrument's wire out of `wanted_wires`' output in
  `reconcile_feeds` before the rest resolves against `engine.stream_at`.
  `reconcile_feeds` stays untestable, but `wanted_wires` is pure with an
  injectable index and the partition can be unit-tested there.

  **`ConfigField::Virtual` does not survive, and neither does
  `Port::synthesised`.** With no minted port there is nothing to flag. That also
  deletes the default-hidden rule in `StripKey::shown_by_default` and the
  `config-synthesised` note - which between them are the whole of why enabling
  the switch appeared to do nothing. `synthesised` was kept as a category on the
  grounds that a metronome or a test tone would answer yes; under this shape
  those are synthetic *devices* too, so the category goes with it.

  **Identity moves from the `PortId` to the reserved `GlobalId`.** The argument
  for the port was that routing, recording and the traffic window key off an
  identity that has to survive a restart. A reserved graph id answers that. What
  is *on* becomes an ordinary stored desk setting - the shape `set_autostart`
  uses - and that setting is what republishes the device after a restart and
  after `clear_graph`.

  **The strike queue's far end moves** from the desk port's index to the
  synthetic node's MIDI output port, and the ordinary link machinery carries it
  onward. `Sender::has_reader` re-minting stays exactly as it is.

  **The migration inverts.** The old hazard was a stored port with the flag and
  no rule coming back silent. Now there is no port to carry a flag, so a stored
  desk keeps its flagged port **as an ordinary input port** - the person's
  routing and strip survive - and the load path writes a link rule on it naming
  the new device, then drops the flag. One-shot, keyed on the old flag.

  **A consequence the user accepted rather than a defect**: the switch alone
  makes no sound until the device is named on a channel. That is the hardware
  experience, which is the point.

  **Added scope 2026-09-06: the injection step gets processor-level tests.**
  Asked for by the user. Today the strike queue's reading end is drained inside
  the PipeWire bridge - `Bridge::inject` in `bridge.rs` - so the hand-off from
  the queue into a channel's events only happens where a real stream exists.
  That is why coverage stops at `SharedState`: `virtual_instrument.rs` proves
  bytes reach the *sender* and that the queue is re-minted, and nothing proves
  they come out the other side into a cycle. Lift the drain off the stream so
  the mixer rig can drive it, and pin it in `mixer/tests.rs`, which already has
  `feed_events`, `cycle()` and `published_events()`.

  **Not a new `crates/livemix/tests/` target**: `testing.rs` is `pub(crate)`, and
  `mixer/tests.rs` against that rig already *is* the processor-level suite. A
  second target would fragment the one place the audio path is provable, given
  `crates/e2e` builds livemix `without_audio` and cannot see it at all.

- [ ] **An *Internal* / *External* filter, beside *Audio* and *MIDI*.** Asked
  for by the user 2026-09-06. **Queued, not dispatched - it goes behind the
  device work above**, which is what mints the `is_synthetic` bit the filter
  reads and what creates the first internal device there is to filter.

  The routing window already carries two runs of filters per side: what kind of
  *thing* an end is (`RoutingKind` - devices, inputs, buses, outputs, control,
  feedback) and what kind of *signal* a line carries (`RoutingSignal`), the
  second being its own run because it is a different question. This is a third
  by the same reasoning.

  Four decisions, all the user's, taken 2026-09-06:

  - **Internal means livemix made it** - the virtual instrument and its future
    siblings. Another program's softsynth is External alongside a USB keyboard.
    This rides on the bit livemix sets when it publishes the node, so it is a
    fact rather than a guess off a port's properties.
  - **The toggle narrows the whole side**, not only the device run: livemix's
    own inputs, buses, outputs and control ends are Internal, so switching
    External off leaves the desk alone.
  - **The device picker groups rather than filters.** The drop-down in the rules
    window keeps no toggle; it separates its entries under two headings, your
    own devices and hardware.
  - **Both sides show by default**, so enabling the instrument is visible at
    once.

  **One interaction to resolve before building.** Every kind in the window
  except *Devices* is already livemix's own, so on today's desk *External off*
  and *Devices off* mean the same thing and the new run is redundant with a
  control that exists. What earns its place is the case the work above creates:
  once the device run holds both a USB keyboard and the virtual instrument,
  Internal/External is the only thing that separates them. So the toggle's real
  work is *inside* the device run, and its effect on ports and buses is the part
  that overlaps. Decide whether that overlap is an acceptable convenience or
  whether the two runs should be reconciled.

- [ ] **`reconcile_feeds` drops the strike queue when the port index merely
  moves**, where it could keep it and re-index. Harmless now - the next strike
  remakes the queue and carries its own bytes - so it costs one control-plane
  pass. Doing it properly means keying `Bridge::inject` on the `PortId` as well
  as the `PortIndex`, which is what tells an index that moved from a port that
  was replaced, across `bridge.rs`, `feeds.rs`, `transport.rs` and `mod.rs`.
  `reconcile_feeds` needs a real PipeWire stream and is read rather than tested
  either way. **The device work above may delete it**, and that worker will say
  so; do not dispatch this until it reports.

- [ ] **Dropping the idle fallback also changed the audio pass, and that is a
  reverb tail.** Left by `bb82db14`, named by the worker rather than guessed at.

  `mix_buses` skips a bus when `!bus.carries.audio`. That gate is not new; what
  is new is that an idle audio bus now answers `false` where the fallback used
  to make it answer `true`, so **unrouting the last source from a bus with a
  reverb or a delay in its chain cuts the tail instead of letting it ring out**.
  Nothing tested this before and nothing tests it now.

  **The one-line fix is wrong**: `Chain::is_active` is true for any enabled
  slot, so gating on it would keep every bus with an EQ on it walked for ever,
  which is the cost the gate exists to avoid. What is wanted is a chain saying
  whether it still has something to *emit* - a tail that has not decayed - which
  is a question the plugins do not currently answer.

  **Worth separating in your head**: the user asked for a rule about what a
  strip *greys*. That the same value also decides which buses the audio pass
  walks is livemix's own coupling, and this is where it bites.

- [ ] **A DCA's carries is summed on the surface, not published by the desk.**
  `dca_carries` in `strip.rs` unions the published `carries` of a DCA's targets.
  Every input to that union is a desk-computed fact, so nothing is being
  guessed - but it is the one channel whose answer is not published, and a
  `DcaUpdatedEvent` field would need a recompute fan-out whenever any target's
  answer or assignment moved. Recorded as a decision, not an oversight.
  **Consequence to look at**: an unassigned DCA now greys and draws no meter.

- [ ] **The greying wants a browser check, and nobody has run one.** Two things
  the worker could not verify from a worktree without a `dist`: an empty channel
  now greys its whole strip, and an unassigned DCA does the same. Both are the
  intended answer and both are new on screen. `E2E_SHOTS` and reading the frames
  is the check; the DCA tests that exist press menus and links rather than a
  fader, so they are expected green and that is a read rather than a run.

- [ ] **`./win-build.sh -c` has not run since `PortChannel` gained a field.**
  The WASAPI backend is `cfg(windows)` and nothing in the Linux sweep compiles
  it, so a `mixer::` type change is exactly what it would catch. Wants the
  worktree `WIN_MOUNT`.

### A tap that records audio, notes, or both

- [x] **A track says what its tap captures, and both is one of the answers.**
  Landed 2026-09-06 (`b3754a6d`, `6c4d7323`, `4b3e6c73`, `1fee15de`).
  `api::TrackCapture` stored as `ConfigField::Capture`; a lane on a bus records
  a take of each kind and plays both back in one cycle.

  **The brief's premise was half wrong and the worker corrected it**: the
  *sample* ring was built unconditionally, but the *event* rings only when
  `signal.is_midi()`, so a lane asking for both would have found no event ring
  at all. Each ring is now built when its own half is wanted, which also stops a
  MIDI lane paying for a sample ring it never writes.

  **A bug it exposed and fixed**: `export::render` walked every take on a lane,
  so a lane holding only notes handed back a WAV of silence and called it the
  take - a wrong answer rather than a refusal - and on a mixed lane the `.lmid`
  decided the rate and width of the whole render.

- [ ] **Playback is not gated by the capture setting**, and the cost is worth
  watching rather than paying blind. It follows what the *feed point* offers, so
  you can record both, set capture to audio only, and still hear both takes -
  which is the right answer for a setting that says what to *record*. But it
  means **any lane feeding a bus provisions both ring pairs and runs both poll
  paths every cycle**, about 256KB and one extra poll per lane. Nobody has
  measured whether that shows up on a desk with many lanes. Revisit with a
  measurement, not a hunch.

- [ ] **Three smaller things the capture work left**, all named by the worker.
  `export::take` on a single MIDI take still refuses through a failed
  `file::open` rather than by asking what kind it is - graceful, and
  pre-existing. The `records` block in the lane menu (Rate / Channels / Samples)
  describes the audio half only on a lane holding both. And **no browser test
  presses the picker on a bus lane**, because the suite's `one_lane` builds an
  input port and making a bus-tapping lane through the UI was more scaffolding
  than the assertion was worth; the engine tests cover the bus case.

### A synthesizer in the chain

**Queued, not dispatched. It goes behind the virtual instrument work**, because
that work changes what feeds a chain and where a strike lives, and a synth built
against the old shape would be built twice. Asked for by the user 2026-09-06,
who left the architecture to the implementing agent and said to pick the
recommended options.

**What it is**: a builtin plugin that takes notes in and puts samples out,
in-chain - multiple voices, a choice of generator, and the usual controls a
table synth has.

**What is already here to build on, and it is more than it looks.**
`PluginKind::Generator` already makes audio out of nothing in a chain, and its
`waveform` parameter is already a `ParamDesc::choice` over
`["Sine", "Triangle", "Saw", "Square", "White", "Pink"]` in
`crates/dsp/src/descriptor.rs`. That is the generator picker the user asked for,
already spelled, already tested. Parameters are declared in `descriptor.rs`; the
plugin itself implements `reconfigure`, `process` and `reset` from the `Plugin`
trait in `crates/livemix/src/plugins/mod.rs`.

**The one thing that is missing from the trait**: `Plugin::process` is handed
`audio`, `aux`, `outs`, `ctx` and `levels` - and **no events**. The messages
themselves are not far away: they are already buffered per channel in
`PortChannel::events` and the MIDI monitor's widening turns on the same fact. So
this is a matter of letting a chain see what is already sitting there, not of
carrying notes somewhere new.

**The crux, and the thing to decide before writing any DSP.** Today **no port
carries two kinds** - the settled rule is that the bus is the adapter, taking
either signal from a source and handing each destination the half its wire is.
A synth is **the first thing that converts a kind inside a strip**: notes go in
one end and samples come out the other. So either the rule widens for a chain,
or the synth's output lands somewhere the rule already allows. Whichever is
chosen has to be written down, because the rule as stated retires a whole phase
of planned work and must not be quietly undone.

**The user's constraint stands over all of it**: a sampled audio sweep and a
MIDI propagation are two distinct processing steps and neither is forced into
the other's shape. Their own suggested shape honours it - an event-driven pass
that renders a block once, which the audio pass then consumes - and it is the
recommended one.

**Realtime rules are not negotiable here.** No allocation, no locking and no
panicking operations on the audio thread. Polyphony means a **fixed pool of
voices** sized at reconfigure time, never a list that grows when a chord is
played. Note that `BusData::merge` already breaks the allocation ban and is
filed separately; do not copy it.

**Recommended parameter set**, to be confirmed by whoever implements it: the
generator choice above, a voice count, an ADSR envelope, a filter with cutoff
and resonance, detune and octave, and glide. Anything past that is a second
pass.

**A name trap**: `PluginKind::Voice` already exists and is a voice *changer*
(chipmunk and friends), so a synth cannot take that name and "voices" is an
overloaded word in this tree. `PluginKind`'s variants carry
`#[musli(Text, name = "builtin:...")]`, which makes each one **stored text** -
so the name picked is a stored key and cannot be tidied later.

### A piano roll editor under the tracks list

- [ ] **Double-clicking a MIDI track opens an editor below the list.** Asked for
  by the user 2026-09-06. **Not dispatched** - four workers were already out
  when it arrived.

  **Much less new work than it reads as.** `piano_roll.rs` is 593 lines and
  already draws a take's notes as elements rather than one path, precisely so
  they can be pointed at: `Grab` covers `Body`, `Head`, `Tail` and `Velocity`,
  so dragging, resizing from either end and dragging a velocity all work
  already, and `Nudge` holds a drag as one number changing rather than a list
  rebuilt per pointer event. The velocity lane already exists and is already
  drawn under the roll. What it lacks is a *place*: it is drawn inside a take's
  own row in `tracks/takes.rs`, at whatever height that row has.

  So the work is promoting it into an editor pane - opened by a double-click on
  a MIDI track, standing below the tracks list, keys down the left and
  velocities across the bottom - rather than building a roll.

  **The pane is resizable, and the component for it already exists.** `Seam` is
  *the boundary between two things stacked in one box, dragged to divide it* -
  `at` as a fraction, a `min`, and `Seamed::{Moving, Settled, Even}` so a
  double-click on the seam evens the split. `rta.rs` already drives one. Use it
  rather than a second answer to the same question; the tracks list above and
  the editor below are two things stacked in one box, which is what it is for.

  **Quantize does not exist anywhere in the tree** and is the one genuinely new
  gesture in the request.

### Two windows the user reported on 2026-09-06

- [x] **The Rules window.** Landed 2026-09-06 (`0ff20815`, `bff0daa0`).
- [x] **The Log window.** Landed 2026-09-06 (`6f2fab69`).

### The look

**From the visual review of 2026-09-05**, which ran the suite with `E2E_SHOTS`,
put the frames in front of `fable` subagents, and then traced every claim back to
the rule that produced it. **The 108 screenshots are at
`/home/me/.claude/jobs/febefd45/tmp/shots/`** and are worth opening before
picking any item up - each item below names the frame that shows it.

**The standard is the user's, given 2026-09-05**: *a modern and subtle look and
feel; a work space that is simple and efficient and non-intrusive.* Saturated
colour is a signal and is kept for things that are signals; contrast is spent
where meaning lives; one idea is drawn one way in both places it appears.

- [x] **The type `4af3dbb3` shrank stays as it is.** Settled by the user
  2026-09-06: *it looks fine right now.* That commit deleted `$font-size-detail`
  and took the routing `.matrix` and the popover from 14px to 12px, the entity
  table's name field from 1em to 0.7em, the context menu from 0.85em to 0.9em,
  and `.matrix-filter-name` the other way, 0.85em to 1em.

  **Kept here because the last one explains a padding**: those labels growing
  17% inside 2px of side padding is what made the filter bar tight, and the
  answer was to widen `.matrix-filter`'s padding rather than to put the size
  back. So the padding is carrying a font size, and anybody who tightens it
  again will reopen the report it closed.

- [ ] **Two dead rules in the stylesheet, both harmless, both misleading.**
  Filed while landing the icon work.

  `.form-switch-bare`'s nested `&:hover:not(:disabled) > .switch-box {
  border-color: $primary-color }` in `_input.scss` does nothing - the switch box
  has no border any more, and `4af3dbb3` added the `--switch-edge` replacement
  further down the same file without deleting this. Delete it.

  `.matrix-filter`'s `height: 1.75em` never applies: it is a `<toggle>`, and
  `toggle`'s `min-height: $input-height` beats it at every font size the filter
  bar uses. The pills are 32px, not the 25px the rule claims. Either state the
  32px or say what the rule was trying to buy - **a rule that never matched is
  worse than none**, because the next reader takes it as fact.

- [x] **Publish `Carries`, and grey what a strip cannot use.** Landed
  2026-09-06 (`58834aef`, `9e9e2ccf`, `20ac0dd8`, `79cbd0eb`). `Carries` is a
  wire type now, `MidiMeter::Auto` reads it instead of the signal, `Look::notes`
  became `Look::carries`, and the analyze row is drawn and greyed rather than
  dropped - measured, both mutes now at the same y. `MidiMeter` stays, and that
  is settled twice over now.

  A fourth reader of `signal` turned up outside the brief and was fixed with it:
  `control.rs`'s `Reading` for a bus drew only audio bars on a control surface
  for a bus whose own strip drew both.

- [ ] **Three greyed things that do not say why.** `rotary.unavailable` and
  `fader[aria-disabled]` both keep `pointer-events: none`, and `Rotary`'s title
  is its own reading, so only the blocks and the tap picker carry the reason a
  control is pale. **Giving `Rotary` a `why` prop is two lines.** The rule wants
  the reason readable everywhere it applies, not only where it was easy.

- [ ] **The Windows backend publishes `Carries` a pass late.** Its `set_format`
  calls are either inside a reconcile pass or in `rebind`, which only ever sets
  `Format::Audio`, so the between-cycles call that PipeWire got has no
  equivalent there. Harmless in that the answer still arrives, late rather than
  wrong. Pairs with the unrun `./win-build.sh -c` below.

- [ ] **A bus merge allocates on the audio thread.** `entry(&mut bus.notes,
  slot)` in `BusData::merge` grows the per-destination `Notes` list with
  `Vec::resize_with` inside the cycle. **`AGENTS.md` bans this outright** and the
  ban is not a style rule: a realtime thread that allocates can be made to wait
  on a lock it never took. It is pre-existing and amortised - once per slot - but
  **the bus change of 2026-09-06 makes many more buses reach it**, because a bus
  now merges whenever a keyboard reaches it rather than only when it was made
  MIDI. The fix is to provision in `attach_bus_output`, where the destination is
  already known and the control plane is already doing the work. Found by the
  worker that wrote the gate, reported rather than folded in.

- [ ] **Removing an output port a bus was driving leaves the synth sounding.**
  `remove_port` resets `BusOutputMix` and drops whatever notes that bus was
  holding without releasing them. The input side does this properly - it defers
  the releases through `midi_pending` - so the asymmetry is the tell, the same
  shape as the input-port routing fault that `ca26d57d` closed. Pre-existing,
  found 2026-09-06. A note left on with nothing on screen holding it is the
  worst kind of stuck: there is no key to let go of.

- [ ] **The plugin chain needs a floor.** Answered by the user 2026-09-06: a
  short panel should keep the rail and let the strip scroll, rather than the
  chain giving up its space until there is no drop target left. `fader-short.png`
  at 700px is the frame - no rail, nothing to drop onto, and no way to tell that
  is what happened. Give `strip > .strip-row[data-grow='fill']` a minimum and
  let the strip overflow; check what that does to a strip carrying every
  optional row before calling it done. **The empty rail stays on strips that can
  never host a chain** - DCA, send, bus-out, direct-out, MIDI - because it is
  what keeps mute, solo, the readouts and the fader on one baseline across strip
  kinds, and that baseline is what a person scans horizontally across a mixer.
  So this is a floor, not a removal.

- [ ] **A type token still means three sizes.** Most of the geometry item
  landed 2026-09-05 (`4af3dbb3`) - the ticks are `$hint-color`, the two
  spellings of a 1px edge are one `ring`, `.btn` is off the padding scale, and
  `.entity-cell` and `.entity-input` are the same size, so a cell no longer
  jumps when you click into it. **Its first bullet was a false premise and was
  undone 2026-09-06 (`95f3bdf6`)** - see *Not a work item*. **What is left is
  the scale itself**: the eight-step em scale sits on three px bases now that
  `$font-size-detail` is gone, so `$text-sm` is still a menu size, a matrix size
  and a strip size rather than one size. `$text-note` and `$text-row` are 6%
  apart and both appear inside one `menu`. Measured, not claimed.

- [ ] **A red-green eye loses a fact about signal flow.** Pre-fader against
  post-fader is `$danger` against `$success` **and nothing else** - no glyph, no
  position, no label - in `chain-drop`, `chain-slot`, and
  `.matrix .matrix-cell > chain-slot`. This is the one place on the desk where
  hue alone carries something a person needs. `.dsp-chart-column`'s bands and
  `.rotary.warn`/`.hot` are hue-only too, though the rotary's pointer angle still
  carries the value. **Leave the matrix's connected/off/impossible alone** - that
  one is carried by glyph shape and survives intact.

- [ ] **"Off" and "impossible" differ by 3% opacity**, on the two states a person
  scans a routing row for. `.link-toggle.off icon` is 0.15 against
  `.matrix-void icon` 0.12, and both are effectively invisible. Raise "off" to
  something legible and give "impossible" a different treatment rather than a
  fainter version of the same one. `routing-effect.png`,
  `matrix-device-voids.png`.

- [ ] **The knob's value ring never tracks the value.** `.rotary-dial::before`'s
  `conic-gradient` fills 45deg to 315deg with `--rotary-color` unconditionally
  and only `opacity` varies, so a knob at zero is a full green ring at 45%. The
  default colour is `$success-color`, which also means link-active, clear and
  connected. Sweep the gradient stop with the value on a neutral track, and give
  the ring a colour that is not the success one. `knobs-on-a-surface.png`.

- [ ] **Colours that ignore the theme.** `$plot-background-color: #14161a` is a
  literal used by five plot surfaces - the only dark ground in the light theme,
  square-cornered against rounded panels. Its companions assume it, so the
  darkness is deliberate; whether the hole punched in the page is, is the
  question. Separately, six raw `rgba($dark-color, ...)` sit where every
  neighbour uses `theme.lift`/`sink`: `.tracks-take.selected`'s ring, `.stale`'s
  hatching, `.piano-row-black`, `.piano-row-octave`, `.surface-remove`. They read
  in light and wash out in dark.

- [ ] **Motion disagrees with itself, and one cue animates to nothing.**
  `@keyframes control-learning` takes its 1px outline to `transparent` at 50%, so
  **for half of every cycle nothing says the desk is waiting for you** -
  `midi-learning.png` caught it mid-cycle showing no indication at all. The three
  attention animations also disagree: `record-pulse` and `control-learning` are
  1.4s ease-in-out, `toolbar-solo-blink` is 1s `steps(1, end)`, a hard flash and
  the loudest motion on the desk.

- [ ] **One idea, drawn twice or more.** Each is small; together they are why the
  surface does not read as one system.
  - **Four "drop here" recipes**: `@mixin drop-target`,
    `.window-dock-drop-region`, `.window-joining`, `.tab.tab-ghost` - and the
    dock one covers a quarter of the screen.
  - **Three green/amber/red triads**: `$success/$warning/$danger`, `$plot-*`,
    `$meter-*`. They roughly agree in dark and diverge badly in light, where one
    "clear" state is drawn `#2b7526` in one place and `#87e475` in another.
  - **Three swatches**: 0.85em circle, 0.75em square, 6px square.
  - **Two tabs in one window**: `.window-tabs > .tab` explicitly undoes `.tab`'s
    ring and replaces its active wash with plain `$raised-color`.
  - `.bus-token` is `$warning-color` while `$bus-color` exists and is what
    `block.sources` uses, so **a bus reads as a warning in the DCA editor and as
    itself in the strip**.
  - `.help-hit` and `.help-hit-current` are `$warning-color`, which in light is
    near-identical in value to `$solo-color` - **the manual's search highlight
    reads as the solo treatment**.
  - `@include reading` dresses `input.transport-clock`, which is editable, the
    same as four readouts that are not.
  - `block.solo` and `block.solo-safe` share one `block-variant($solo-color)` for
    two different states.

- [ ] **Two places where a long name starves what the page is for.**
  `.data-table`'s key column is `auto` and unbounded, so one long window id
  renders every value as four characters on `raw-page.png` - a page that exists
  to show those values. And `.group-title` is the only monospace heading in the
  application, inside a `width: 0; min-width: 100%` box, so **"Buses" renders
  "B…" over a one-strip group with 800px of empty mixer beside it**. That one is
  not the rig: the window is 1265px wide.

- [ ] **Six raw pixel grip sizes in `_tracks.scss`** - 4, 6, 6, 7, 8, 8 - none
  off `$padding-*`. `AGENTS.md`'s *a value off the scale is a bug* is written
  about `gap`, and these are **hit targets**, where the argument is stronger.

## New tasks

**The intake.** Provided as written - by the user, or by an investigation
running alongside - and the lead vets each one and files it under a group above,
or opens a group for it. An entry sits here only until it has been read.

- **The manual says nothing about the virtual instrument.** The keyboard landed
  2026-09-06 with a window, a switch on the audio page and five browser tests,
  and `crates/web/assets/help/` does not mention it - so the one place a person
  reads *before* finding a thing does not have it. The same shape as the piano
  roll's gap, which `49d60709` closed: a section where the reader already is,
  rather than a page of its own. `60-midi.md` is where an instrument that feeds
  the desk belongs - and **wait for the device work**, because what the manual
  has to describe changes from a switch that makes a channel appear to a switch
  that offers a device you then connect, which is the same sentence `60-midi.md`
  already writes about hardware.

- **Three orphaned doc comments in `routing.rs`** — above `struct Effect`,
  `fn head_icon` and `fn filters` — each a truncated paragraph stranded above
  the next item's real doc, and each warning under
  `clippy::empty_line_after_doc_comments`. They look like residue from a
  comment-strip pass. A fourth above `drift` went with the ellipsis on
  2026-09-06; these three were left because deleting somebody else's stranded
  prose is not the same job as deleting your own. Read what each was
  describing before removing it - one of them may be a claim worth keeping
  somewhere real.

- **A value fill anchored at the minimum is wrong for a bipolar parameter, and
  the slider and the rotary have the same question.** The new slider's travel
  fills from the minimum, which is right for a gain and wrong for anything whose
  zero is the middle of its range: the pitch shifter at **0 Hz draws a 40% fill**
  (`plugin-slider`/`plugin-pitch` frames, 2026-09-06). The open rotary item -
  *the knob's value ring never tracks the value* - is the same defect on the
  other control, and **one decision fixes both**: anchor the fill and the ring at
  the detent rather than at the minimum. Worth doing together so the two do not
  arrive at different answers, which is exactly what *one idea, drawn twice* is
  about.

- **The plugin panel scrolls sideways at 320px**, which is what clips the `∞`
  chip the visual review saw and could not trace. Found 2026-09-06 while
  regridding the editor. The harness's dock is 320px and is not itself a defect,
  but a panel that scrolls horizontally is one wherever it happens.

- **Generated Rust is written unformatted, and it looks like data loss.**
  `cargo run -p tools -- iso3166` emits one-line struct literals where the
  committed file is rustfmt-expanded, so a bare regeneration produces a
  ~1,200-line diff that is pure formatting; `iso639` emits an unsorted `use`.
  Anyone regenerating these will think they destroyed the file. The generator
  should run `rustfmt` over what it writes. Found 2026-09-06.

- **A dead guard in `generate::write_entries`**: `&& !flag.eq_ignore_ascii_case("UN")`.
  No row in `to-3166.csv` maps a language to `UN` - checked, zero - so it never
  fires against the current data. Either it is guarding against a row somebody
  might add, in which case say so beside it, or it goes.

- **`crates/api/Cargo.toml` depends on `locales` and nothing under
  `crates/api/src` uses it.** Seen 2026-09-06.

- **The flag rule cannot see a locale whose country no language maps to.** The
  vendored set is derived from `crates/iso639/data/to-3166.csv`, so a future
  `Locale::ALL` entry naming a country outside it draws the UN flag and
  `download-icons` will not fetch its real one. Closing it means unioning
  `Locale::ALL`'s countries in, which needs `tools` to depend on `api` - and
  `tools` runs on Trunk's pre-build hook, where `api` is far too much to build.
  Recorded rather than chased: the fallback is visible and correct, so this
  costs a flag rather than a failure.

- **Opening a plugin editor turns the chain scan on for a host nothing is
  drawing.** `refresh_taps` gates the chain ends on `plugin_out_views`, which is
  exactly right for the matrix - the routing window mounts a `PluginOutsWatch`
  per effect it shows, so a chain end is never drawn unwatched. But a *plugin
  editor* mounts the same watch, and that turns the two chain peak scans on for
  a host whose chain ends nobody is looking at. Two peak scans per block,
  measured and reported 2026-09-06 rather than fixed: a precise gate wants a
  second view kind and its own protocol message, which is more machinery than
  the over-read costs. Recorded so the next reader knows it was weighed.

- **`SampleTarget` has chain variants now**, `ChainIn { host }` and
  `ChainOut { host }`, so a new exhaustive match over it has two more arms to
  answer for than it did before 2026-09-06.

- **A held note whose channel stops carrying events is dropped rather than
  finished.** `BusData::sounding` brings a bus back for one more merge so a
  destination that stops being fed still gets its note-offs - but it is not
  raised where the channel stopped carrying events or stopped being ready. There
  is nowhere to send a release in that state, which is the argument for leaving
  it; it is recorded because "dropped" and "finished" are different and only one
  of them leaves a quiet synth.

- **`PreparedCurve::new` states where a gate opens for a second time, and now
  slightly stale.** `crates/livemix/src/plugins/dynamics.rs` computes the
  expander's fast-path boundary as `threshold + knee.max(0.0) * 0.5 +
  FAST_PATH_GUARD_DB`, which still carries the half-knee offset that
  `expander_out_db` stopped honouring on 2026-09-06. **Not a bug** - the region
  is `Above(edge)` and a larger edge is strictly conservative, so it stays a
  subset of the true identity region - but it costs a gated expander with a wide
  knee a few samples of fast path, and it is a second statement of a rule that
  now lives in one place. Reported rather than fixed.

- **The manual may still say an expander's knee applies at any ratio.**
  `crates/web/assets/help/` was not read when the rule changed on 2026-09-06, so
  if it describes the knee that sentence is now stale. Cheap to check and nobody
  has.

- **`ConfigField::PORT`'s doc comment is wrong, and it misled the lead.** It
  says "the configuration a port carries, in the order a dialog lays it out" and
  is nothing of the kind: every caller - `add_port`, `add_port_with_id`,
  `web.rs`'s per-event broadcast and `take_state_dirty` - uses it as **the set of
  config values the server broadcasts for a port**, so taking a field out of it
  stops the browser ever learning that value. Found 2026-09-06 when a brief of
  mine read it as the dialog's field list and told a worker so; the worker
  checked instead of believing it. Fix the comment.

- **A MIDI bus is still offered settings a bus carrying notes has no use for** -
  the meter tap, solo safe and the desktop switch. `Config::carries_notes`
  answers only for ports, deliberately, because extending it to buses changes
  `buses::` behaviour nobody asked about. The same shape as the port fault fixed
  2026-09-06, and the obvious next one.

- **`MidiMeter` on a MIDI port can still be set to `Off`**, asking a port with no
  audio to draw an audio meter. Left alone 2026-09-06 as the one meter setting
  that plausibly applies; recorded so it is a decision rather than an oversight.

- **DCAs are offered on a MIDI strip's dialog.** A DCA is a fader, meaningless
  for notes - but a DCA also carries mute, and a MIDI strip does draw a mute.
  Flagged 2026-09-06 rather than decided. Written then as *the virtual
  instrument's dialog*; the instrument has no dialog of its own once it becomes
  a device, but the question stands for every MIDI strip and always did.

- **Whether a lane can record from a MIDI port at all was never verified.**
  Cheap to check and nobody has. The clause that used to follow this - that
  arming the instrument from its strip needs the strip shown first - goes with
  the default-hidden rule the device work deletes.

- **The controller/surface confusion still stands in three places**, all left
  2026-09-06 because another worker held the file and a comment-only sweep of it
  would have been a pure merge hazard. `crates/e2e/tests/e2e/mixer.rs` calls the
  *mixer* a controller in a dozen doc comments and in the test name
  `hiding_a_strip_shows_on_the_controller_that_asked`. `mix.rs`, `mix_view.rs`
  and `strip.rs` call the *mixer* a surface. And `crates/livemix` carries the
  mirror error - `audio::control`, `mixer/testing.rs`, `mixer/tests.rs`,
  `shared/control.rs`, `mixer/capture.rs`. The `crates/midi` half of it and the
  `AGENTS.md` line quoting it were fixed the same day. **Renaming a test is not
  free** - it moves in `main.rs` too.

- **There is no help page about the on-screen surface at all.** `05-concepts.md`
  mentions it in one parenthesis and `60-midi.md` is entirely about hardware, so
  the one place a person reads before finding a thing does not have it. Noticed
  2026-09-06 during the vocabulary sweep; the same shape as the piano roll's gap
  that `49d60709` closed.

- **`format_value`'s scale boundaries are not round-trip stable.** `Unit::Hz`
  switches to kHz at `>= 1000.0` but prints the sub-1000 branch with `{:.0}`, so
  `999.6` prints `1000 Hz`, which reads back as 1000 and reprints as `1.00 kHz`.
  `Unit::Ms` has the same seam at `10.0`. No shipped parameter's sampled values
  land in those windows, so the sweep test passes - but a drag can land there and
  the readout then flickers between spellings across an edit. Pre-existing;
  typing into a reading (`593faaab`) only made it visible.

- **Double-clicking a plugin reading no longer resets the parameter**, because
  the first click opens the field and the field swallows the second. Double-click
  on the slider or the row's name still resets, and both are pinned as of
  2026-09-06 by `the_row_resets_from_its_slider_and_from_its_name`. Confirmed
  wanted by the user; recorded because the behaviour changed, not because
  anything is outstanding.

- **A control surface does not honour `MidiMeter` at all.** `Control::look` in
  `components/control.rs` computes `midi: port.signal.is_midi()` and never reads
  the preference, so a channel told to always draw a MIDI band gets it on the
  mixer strip and not on a surface. A missing feature rather than the conflation
  fixed on 2026-09-06, and it wants the same three-way split `Look` now has.

- **A port stored with `desktop = true` before the MIDI axis landed can never be
  cleared.** `Config::desktop` returns `None` for a port carrying notes, so the
  dialog draws no toggle - but `Shared::desktop_controls` filters only on
  `p.desktop` with no signal check, so the port stays in the desktop menu with no
  UI left to take it out. Migration-shaped and narrow. Found 2026-09-06.

- **`Config::desktop`'s doc comment is `solo_safe`'s**, copy-pasted: "Whether
  this strip is currently exempt from an in-place solo." One line.

- **A bus link that is disabled hangs its notes.** `rebuild_routes` drops it from
  `input_slots`, so `merge` never visits it again to release what it was holding.
  The same family as the filed `remove_port` fault and the same fix: the control
  plane hands the notes to `midi_pending`. Found 2026-09-06 while writing solo,
  which does not widen it.

- **A MIDI panic forgets direct-out trackers but not bus trackers.**
  `deliver_direct_events` clears `direct.notes` and leaves `bus.notes` and
  `link.notes` believing notes are sounding, so a later gate emits note-offs the
  panic already covered. Harmless, inconsistent.

- **Soloing an output port opens no path, so every event path gates** - the exact
  mirror of it dimming every audio path in place. Existing output-solo semantics,
  mirrored rather than reinterpreted 2026-09-06. Recorded in case the audio
  behaviour was itself never intended.

- **`gain::Db`'s `Display` prints `-∞` for any infinite value, positive
  included** - `write!(f, "-∞")` under a bare `is_infinite()`. Unreachable from a
  fader, so latent rather than live, but it is a sign-losing branch sitting
  beside code that now round-trips infinities on purpose.

- **The fader's typed value has no keyboard door.** `PressReadout`'s Enter and
  Space synthesize a click, which now means unity after the settle. Opening the
  field without a pointer is not possible. Not asked for; recorded as a gap
  rather than a gesture somebody invented.

- **A DCA row in the settings dialog stacks in a narrow form**, so the unlink
  cross lands under the token. House behaviour for every entity table in a narrow
  form and consistent with that dialog - but a two-cell row of a short token and
  one icon is where the collapse buys nothing. An opt-out needs a `class` prop on
  `EntityTable`.

- **A DCA's own colour is never drawn in either DCA list.** `.dca-token` is
  `lit($dca-color)`, a fixed theme colour, while `DcaConnect` still passes
  `style={dca.style.port_style()}` on its rows - which only sets `--port-color`
  and is therefore inert there. Seen 2026-09-06.

- **What the first adversarial pass did not reach**, recorded 2026-09-05 so the
  next pass does not have to rediscover its own edges. The pass covered the MIDI
  recording and playback path, the piano roll, undo, and the request handlers,
  and produced the two groups above. It left:

  - `plugins/pitch.rs` and `plugins/shift.rs`, 1,374 new lines, scanned for
    panicking operations only - the indexing is bounded and the float casts
    saturate. **The DSP itself is unreviewed**: whether the shift tracks pitch,
    whether the window locking is right, whether `OCTAVE_MARGIN` is well chosen.
    That is a listening job as much as a reading one.
  - `sweep/src/colours.rs` and `tools/src/main.rs`, not read at all.
  - The component and stylesheet extraction run - `readout.rs`, `raw.rs`,
    `inline_toggle`, `toolbar`, `clock`, `_glyphs.scss` - checked for selector
    contracts on the piano-roll surface only. **Whether every `data-test` an
    older browser test depends on still lands where the extraction left it was
    not verified.** The cheap gate is `cargo test -p web` for the l10n pair,
    which needs no browser, then `cargo test -p e2e -- --last-session`.

- **The long form of "which side is this channel" is a fourth spelling, and it
  is the only localized one.** `components::control::channel_name(channels,
  channel, l10n)` answers mono / left / right / channel N through Fluent, handles
  more than two channels, and titles the polarity controls. `channel_side`,
  landed 2026-09-05, answers the same question as bare ASCII `M`/`L`/`R` for
  labels and column heads with no room for a word. The two are deliberately
  different lengths and nothing says so - and **whether the short form should be
  localized at all is a question rather than work**: a language that does not
  write left as `L` has no answer here today.

- **`Port::channel_label` and `Port::absent_channel_label` still spell `L`/`R` by
  hand.** Both in `state.rs`, and both the *full* label - `"{name} {side}"` -
  rather than the side alone, which is why they were left out of the
  `channel_side` unification. They disagree with each other on purpose, and the
  purpose is worth re-checking rather than removing: `channel_label` returns the
  bare name for a mono port, while `absent_channel_label` always appends a side,
  because it names a channel the port does *not* have and so cannot ask the
  port's own width. Passing it through `channel_side` would make it say `M` for a
  channel that is missing, which is wrong. If they stay hand-written, the reason
  belongs beside them rather than in this note.

- **`.chain-slot-glyph` is `.toolbar-glyph` at a different height.** Both in
  `_glyphs.scss`, both sizing an `<inline-toggle>` against the same three element
  declarations; the chain one is `height: 80%` and adds
  `--icon-color: currentColor`. **Deliberately not collapsed** with
  `.toolbar-press` on 2026-09-05, because the height is the whole point of each
  and a shared base whose one distinguishing property is always overridden is not
  obviously better than two rules. Recorded so the next reader knows it was
  looked at and left.

- **Six things the visual review saw and could not trace**, 2026-09-05. Each
  needs somebody to find the rule before it is work, and the first is the one
  that would cost most at a desk:

  - **Mute rows drift out of horizontal line between strips of different kinds**
    - y≈369 against y≈427 in `strip-layout-columns.png`. Probably an optional
    row pushing into the flexible chain rather than reserving a slot. Mute and
    the fader's 0 dB mark are the two things a person scans horizontally across
    a mixer, so this is worth the tracing.
  - Window titles **wrap inside `.window-title-lone`'s fixed
    `height: $title-height`**, which should clip rather than grow, and the two
    panels' bodies then start at different heights (`transfer-meters.png`).
  - `∞:1` clipped at the expander panel's right edge, and the plugin panel's
    right gutter differs from the DSP panel's, ~11px against ~24px. **May be the
    320px rig.**
  - "Minilab3: MCL" clipped mid-glyph with no ellipsis
    (`routing-output-feeds.png`).
  - Several close greys used as filled control backgrounds in the settings panel
    that do not look like one token, unmeasurable from a PNG.
  - Two nested scroll regions in the manual, and content clipped at the panel's
    top and bottom with no rule or fade (`help-rules.png`).

- **A drawn note is clamped to the part, and nothing says so on screen.**
  `Tracks::draw_note` holds a new note inside `offset..offset + part.len`,
  because `want_notes` only asks the server for the notes over that stretch and
  one written past the end would be stored and then never drawn again. So
  double-clicking within one grid step of a take's right edge silently gives a
  shorter note than double-clicking anywhere else. **It is the right behaviour
  and it is invisible.** Whether it deserves saying, or whether the take should
  instead grow to hold the note, is a question about what a take's length means
  rather than a defect.

## Standing tasks

**Neither of these is pruned when it is done, because being done is temporary.**
Everything else on this list is finished once and struck off; each of these runs
again the next time the condition under it is true, so they carry no checkbox -
a box that can never stay ticked says the wrong thing about the item under it.
Both were established 2026-09-05, the day the first of each was run.

**The condition for both is the same**: `main` has moved and `origin/main` has
not. Nothing here is ever pushed, so `origin/main` is a fixed marker that moves
only when the user pushes - which makes `git log --oneline origin/main..main`
exactly *what has landed that nobody outside this machine has seen*. Run each
against that range, and **against a batch rather than against every commit**: 31
had piled up before the first pass, and a pass per commit would have found less
while costing more. The judgement of *enough* is the lead's, and a run of work
that touched one area is the unit worth reading, not a count.

**Last run** - the one thing on these items that has to be updated each pass,
because it is what makes the range computable next time:

| review | last run against |
|---|---|
| adversarial | `ba9cdead`, 2026-09-05 |
| visual | `ba9cdead`, 2026-09-05 |

### An adversarial review of what has landed and not been pushed

One agent, in a worktree of its own, **read-only**: it reports and does not fix,
so that what it finds is triaged here rather than folded into `main` by whoever
happened to find it. It reads commit by commit as well as in aggregate, because
a defect a later commit hid is invisible in the final diff.

What it reads against is `AGENTS.md` - the realtime rules, the panic ban, the
lock order that holds today and is guarded by nothing, the comment that no
longer describes its code, the test that would still pass with the feature
removed, the seam left half wired. **Findings come back ranked, each with a
failure scenario**: file, function, the state that produces it, and the wrong
answer it gives. Anything without a failure scenario is an observation and is
reported as one - a review that cannot say what breaks is a style pass wearing a
severity column.

It is told what this file already parks, so a known and deliberate decision is
not re-reported as a finding every pass.

### A visual review of the surface as it renders

One agent, in a worktree of its own, **read-only**. It harvests screenshots from
the snapshots the e2e tests already take -
`E2E_SHOTS=<absolute dir> cargo test -p e2e -- <filter>`, an absolute directory
so the images do not land in the checkout - and **does not add snapshot calls to
make more**, because what the suite already photographs is the surface the suite
already covers. It then puts the images in front of `fable` subagents for design
feedback, and **verifies every claim against the stylesheet before it becomes a
finding**: a screenshot tells you something looks wrong, never why, and a
subagent describing one can be confidently wrong about the cause.

**The standard is the user's, given 2026-09-05, and is not the reviewer's to
revise**: *a modern and subtle look and feel; a work space that is simple and
efficient and non-intrusive.* In practice - saturated colour kept for things
that are actually signals, contrast spent where meaning lives and nowhere else,
density that suits a long session at a desk, and one idea drawn one way in both
of the places it appears. Two greys three percent apart are a defect rather than
a nuance.

Findings name the token or the rule that produces them, and separate what was
traced from what was only seen. **The harness's own ~320px docked window is not
a defect** and is the first thing to rule out on anything that looks cramped.

## Open decisions - the user's, not a worker's

None of these is work. Each is a question that has to be answered before the
work under it means anything.

- **A MIDI lane's tap point is decorative.** Nothing stands between two points of
  a MIDI strip — trim, polarity, balance and the fader are all arithmetic on
  samples — so `capture_events` and `play_events` ignore the `Insertion` and
  serve every lane on the target. Both say so in their own doc comments, but the
  surface still offers a tap-point picker on a MIDI lane. **Hide it there, or
  leave a setting that means nothing?**

- **A MIDI lane still provisions its audio rings**, about 384 KB apiece and never
  written. Harmless, and it keeps `Formats` uniform so flipping a lane's signal
  cannot find a ring missing. **Worth the memory for the uniformity, or should a
  MIDI lane provision only what it uses?** The lead's answer is *keep them*: the
  same trade as `arrangement_of`'s counter below, and 384 KB against a signal
  flip finding a ring missing is not close.

- **A note edit restates every lane**, because `arrangement_of` takes one global
  note counter. Narrowing it to the recording would put `recordings` under
  `tracks` in the documented lock order. **The lead's answer is to leave it**, and
  it is recorded here rather than acted on: the lock order holds today and is
  guarded by nothing, so adding an edge to it buys an optimisation nobody has
  measured with a deadlock nobody would find. Revisit only with a measurement.

## Operational - the user's to settle

- **A worker in a worktree reported that plain `git` was refused**, 2026-09-05,
  and worked around it by calling `/usr/bin/git` for every command. Its account:
  the `rtk` hook rewrites `git ...` to `rtk git ...`, and the worktree guard then
  refuses that. **Reported rather than reproduced** - it comes from one session's
  experience and was not checked from here, so it is written down as a claim. If
  it is real it costs every worktree agent the same discovery, and the fix is in
  the hook rather than in anybody's instructions.

- **`crates/cli`'s server tests hang, and the loop is not ours.** Two of three,
  intermittently, under load. Measured on the hung process: **400 CPU ticks in
  four seconds, one core flat out** - a busy loop, not a deadlock, which is why
  none of the timeouts tried ever fired. Every stack capture lands in
  `musli_web::ws::Server::run`, in `Select::poll` or `handle_send`. livemix's own
  half is clean: `result = server.run()` breaks, and every other arm waits on a
  `Notify` or a one-second `Interval`.

  Reproduce with `cargo test -p cli --test control -- --test-threads=3` in a loop
  against a concurrent `cargo build --workspace --tests`; it hangs within about a
  dozen iterations. Catch it with a watcher that dumps `eu-stack -p <pid>` once
  the binary has been alive 35 seconds - `timeout` kills it first otherwise,
  which is how the first two sightings were lost.

  **Four things tried and falsified**, which is most of the value: the shutdown
  contract (fixed and kept at `8646fd83`; the hang survived it), `talk`'s
  unbounded awaits (the timeouts never fired), starvation of the current-thread
  runtime (multi-thread changed nothing), and the isolation change `d8686c5e` (a
  full run with it in passed all three).

  **One defect of this shape is fixed upstream and livemix has that fix - and it
  is not the one still biting.** Diagnosed from the
  musli-web source 2026-09-06: `Select::poll` polls a `close_sleep`, and an
  elapsed tokio `Sleep` is `Ready` on every later poll - so once the close
  deadline passed, `Select` handed back `Output::Close` unconditionally and
  `Server::run` spun queueing close frames it could never drain. That is exactly
  the one-core signature above and exactly the two functions every stack capture
  named. Upstream `9200731d5`, *Fix busy loop when the websocket close deadline
  elapses*, routes wind-downs through `begin_closing` so the deadline is re-armed
  and tears the connection down when one elapses while already closing. It is an
  ancestor of the `Release musli-web 0.4.8` commit, and the vendored 0.4.8 in the
  cargo registry carries it along with two regression tests,
  `close_deadline_winds_down_once` and `close_deadline_while_closing_gives_up`.

  **And it is still not our hang. Reproduced on 0.4.8 - the fixed version -
  2026-09-06, so this is a *second* defect of the same class.** `664f3f0f` moved
  the workspace from 0.4.6 to 0.4.8 on 2026-08-31, 51 minutes after the upstream
  fix, and the 2026-09-02 sighting is therefore *after* the fix was already here.
  The run settled which: **285 iterations at 12-way concurrency, 2 hangs**, both
  on `the_desk_is_listed_and_a_strip_is_moved`, at 96.5% and 97.4% CPU, neither
  recovering in 235s and 222s. All 16 `eu-stack` samples land in
  `musli_web::ws::Server::run`, several directly in `handle_send`, and `strings`
  on the hung binary returns `musli-web-0.4.8`.

  **Sequential looping cannot find it, and a clean sequential run means nothing.**
  `CLOSE_TIMEOUT` is 30 seconds and every iteration's process lives under one, so
  30 sequential iterations exercise the deadline path zero times - the first round
  was clean and was correctly thrown away. It needs real concurrency.

  **Evidence, preserved outside `/tmp`**: `/home/me/livemix-cli-hang-2026-09-06/`
  holds the three stack captures, both burst sample sets, both hung run logs, all
  285 iterations, and the three harness scripts, so it is re-runnable. The
  detector was validated against a planted spinner before any of it was trusted.

  **Root-caused by measurement, not by reading.** gdb on **four** hung
  processes, all reading identically: `closing = true`, `socket_send = false`,
  `socket_flush = true`, `out.len = 0`, **`outbound.len = 1`**. Four
  reproductions in all - 2 in 285 iterations, 1 in 335, 1 in 277, every one at
  12-way concurrency. Three things are true at once. The break
  needs `out` *and* `outbound` empty, so it is unreachable. `handle_send` cannot
  drain `outbound` because both its branches are gated on `socket_send`. And
  `socket_send` is only ever set by `Output::Send`, which is unreachable because
  `Select::poll` tests `socket.poll_next` first and an ended stream is
  `Ready(None)` for ever - a breakpoint on the `begin_closing()` in that arm
  (`ws.rs:1202`) hits back to back.

  **Why `9200731d5`'s escape hatch never fires, which is the part worth keeping.**
  That fix bounds a wind-down at `CLOSE_TIMEOUT` by tearing the connection down
  when the deadline elapses. It relies on `close_sleep` firing, and it never
  does, and that was read out of memory rather than argued: on the fourth
  process `close_sleep` held a deadline of `80862.470482894` against a monotonic
  clock of `80918.09` - **56 seconds in the past and still pending** - with
  `driver: Handle::CurrentThread`, so no other thread could advance the wheel.
  Because `Select` is `Ready` on every poll, `run`'s future never returns
  `Pending`, the task poll never completes, and the timer driver never runs.
  **The spin starves the timer that would end it**, so the fix's teardown is not
  insufficient here - it is unreachable.

  **The general lesson, and it is worth more than this bug**: a wind-down that
  depends on a timer cannot end a busy loop, because a non-yielding loop is
  exactly the condition under which the runtime cannot deliver one.

  **The trigger is ordinary client behaviour**: the peer disconnects after its
  request was handled but before the response reached the socket.

  **The report is written** at `~/projects/repos/musli/musli-web-bug.md` and is
  the user's to send. It is an **untracked** file in that checkout, as the
  PipeWire one should be - so if it is ever lost, everything needed to write it
  again is in this item and in the evidence directory. The item claimed twice
  before that a report was drafted there when none had ever been written.

  A duplicate was committed at `docs/musli-web-bug.md` on `cli-suite-comes-back`
  and **deliberately not merged**: livemix does not carry another project's bug
  report, and two copies drift.

  **The `--exclude cli` workaround stays** until this is fixed upstream. Do not
  prune this item; it is a live defect with a capture, not a stale note.

  **Seen again 2026-09-02, and it has a cost the item did not name: the lead
  cannot sweep while workers are working.** A `cargo test --workspace` run with
  three workers building concurrently hung on
  `cli::control::the_desk_is_listed_and_a_strip_is_moved`; `ps` showed the test
  binary at **99.1% CPU for 15 minutes**, one core flat out, which is the same
  busy loop measured before. It got six targets in and stopped. So the documented
  "under load" condition is not an unlucky coincidence - **it is the normal state
  of this team**, and the sweep that is supposed to verify a merge is the thing
  that cannot run.

  Until it is fixed upstream, the lead's sweep is
  `cargo test --workspace --exclude cli --exclude e2e`, with `cli` run on its own
  when the tree is quiet. Say so in the report rather than pretending the sweep
  was clean: excluding a crate because it hangs is a gap in the verification, not
  a tidy result.
- **Report the PipeWire control-mixer defect upstream.** **Not drafted** - this
  item said it was written at
  `~/projects/repos/musli/pipewire-control-mixer-bug.md` and it never was;
  checked 2026-09-06. Everything a report needs is here. In one line:
  `spa/plugins/control/mixer.c` skips a sequence it cannot read a control out of,
  and skips it *before* writing `NEED_DATA` - so an empty sequence is consumed
  and never acknowledged, the producer's buffer is not recycled, and a small pool
  runs out. The quiet cycle is the ordinary one for a MIDI port, so this was most
  cycles rather than an edge case. livemix does not publish empty sequences any
  more, which is the workaround and is right on its own terms. **Check the line
  numbers against current master before sending** - the file has moved before.
- **The MIDI quantum item is half-unblocked.** A control port is linked to its
  controller and to nothing on the audio side, which is the separate driver group it
  needs. The other half is a reading of a running system: which group
  `Midi-Bridge` is actually in, and the fact that this machine has
  `clock.force-quantum` set to 64 - which makes the per-node override inert, so
  the control would quietly do nothing.
- **A browser profile over a metering desk, before any more frame work.** What
  is left of the frame work wants it: the per-bar values `rta.rs` builds every
  frame are a rewrite of how the spectrum is drawn, and `settings.rs` and
  `dsp.rs` top the allocation counts while not being on the frame at all.
  Neither is worth doing on a reading. **Two questions the profile answers**:
  whether the analyser costs anything at a desk's usual size, and whether a
  window's redraw shows up at all beside the meters.

- **The measurement, owed to the user.** Two machines carrying MIDI over a link
  on a real network, long enough that the drift is a number rather than a guess:
  how far apart the two clocks are after an hour, and what the fast path loses on
  that network. Everything needed is in the code and documented; nothing in this
  repository can take it - it wants two machines and an hour.

## Not a work item

- **`set_window_size` cannot narrow a centre pane below about 464px.** The page
  has a minimum width and scrolls itself rather than reflowing, so shrinking the
  browser to 320 changes nothing a rule can respond to. **The only way to reach
  a genuinely narrow pane is to dock a window**, which is a drag onto
  `.window-dock-drop-region`. Measured 2026-09-06 while pinning the log's
  wrapping: the list was 464px at both 400 and 320. Worth knowing before writing
  a test that believes it narrowed something - and it is the reason the
  harness's own ~320px dock is the narrow case rather than a resized window.

- **Log columns have never lined up across rows, and that is not a defect
  waiting to be found.** Each `.log-line` is its own layout container, so a row
  with a long target starts its message further right than a row with a short
  one. It was a grid per row before 2026-09-06 and is a wrapping flex row after.
  Anybody making them align would need a subgrid or a shared template, and
  should know they are adding behaviour rather than restoring it.

- **A single output port carrying both signals is possible and is not needed.**
  Worked out 2026-09-06 while teaching a bus to carry both, then made moot the
  same day: a crossing is relaxed only where an end is a bus, so the bus is the
  adapter and every port stays one kind. Kept because the finding cost real
  reading. One PipeWire port negotiates one `ENUM_FORMAT` - `AUDIO`/`DSP` or
  `APPLICATION`/`CONTROL` in `format.rs::add_port_params` - so one port truly
  cannot do both; **but a livemix port is already a list of PipeWire ports**
  (`PortMapping::channels`), so a mixed port would be n+1 of them and nothing in
  the format code would have to bend. What would be in the way is a convention:
  four sites decide a port is MIDI from channel 0 alone - `finish_output`,
  `Processor::tell`, `deliver_direct_events` and `BusData::merge` - and they
  would want *the* event channel rather than *the first* channel.

- **The virtual instrument's typing layout is settled: `Z` and `X` keep the
  octave.** Answered by the user 2026-09-06, against the alternative of a
  tracker layout that would have bought the full two octaves and cost those two
  keys. So the letters reach `C` to `D#` of the next octave - whites on `A`
  through `L`, blacks on `W` through `P` - over a keyboard that draws two
  octaves and is played the rest of the way with the mouse. **Settled, not to be
  re-asked**: the layout every other on-screen keyboard uses is worth more than
  the extra seven keys.

- **The visual review's fader bullet was wrong, and a green suite said nothing
  about it.** `4af3dbb3` swapped `strip > .strip-row[data-grow='fader']` to
  `flex: 1 1` and the `fill` row to `flex: 0 1`, on the review's claim that
  *spare height goes to an empty plugin chain and never to the fader*. The user
  reported the result and it was undone as a forward edit on 2026-09-06
  (`95f3bdf6`); the rest of `4af3dbb3` is sound and stands.

  **Both halves of the claim failed.** The grey block the review called empty is
  the plugin rail - the drop target an effect is carried onto, and what shows
  where the fader sits between the pre- and post-fader inserts. Sized to be
  usable is not the same as unused, and after the change the rail was one slot
  tall with nowhere to drop anything. And *the fader is the thing a hand reaches
  for* is a preference stated as a fact: the fader already reaches its preferred
  400px whenever there is room, which the review's own `fader-tall.png` shows,
  so the slack was never being taken from it.

  **Two things would have caught it.** The code disagreed in plain English in
  two places that survived the commit untouched - `StripWidget::grow` in
  `components/strip_layout.rs` and the `TALL`/`SHORT` doc in
  `e2e/tests/e2e/faders.rs` both describe the rule the commit inverted. And the
  suite was green before and after, because nothing measured where the slack
  went until `faders::the_chain_takes_the_spare_height_and_not_the_fader` was
  written for the undo. **A visual review may say a frame looks wrong; it does
  not get to conclude why from the frame, and it does not get to restate a taste
  as a defect.** That is the rule this cost us.

- **The fader's floor is a backstop, not the mechanism.** Measured 2026-09-06
  while undoing the above. With `fader: 0 1 400px` against `fill: 1 1 auto`, a
  chain that outgrows the spare room shrinks both rows in proportion to base by
  shrink factor, so the fader keeps `400/(400+chain)` of the height and the
  chain scrolls the rest. Reaching `$fader-height-min` from chain content alone
  wants roughly `6.25 * available - 400` px of rail - about 45 effects in a
  700px window. Three EQs move the fader row by 0px. So `min-height` is there
  for a panel too short for even the proportional share.

- **`ca26d57d` does not block MIDI routing**, checked 2026-09-06 when it was the
  first suspect for the instrument attaching to nothing. Its guard is in
  `InputPort::source_block`/`source_cue`, which only the audio paths read
  (`Bus::mix`, `deliver_direct`). MIDI travels `Processor::deliver_direct_events`
  and `Processor::merge_buses`, which read `channel.events` and never those two.
  `Buses::mix` skipping MIDI buses is correct and is paired with `merge_buses`;
  both halves are covered in `mixer/tests.rs`.

- **Two doc comments in `audio/platform/pipewire/bridge.rs` describe code that
  is not under them.** `Bridge::update_from_client` carries "Restate every
  recording track: where it taps, and which rings it uses." and "Apply one
  plugin setting without rebuilding the host's chains." Neither is what it does.
  Seen 2026-09-06 and left alone; recorded so the next reader does not trust
  them.

- **Two things about chasing a race under `edit_notes`**, kept from the round
  that closed 2026-09-05 (`6fa9de4d`, `26f88167`, `d284ff13`) because both
  change how the next one gets chased. **A race with no yield point in it
  cannot be staged deterministically**, so it was measured instead: two undos
  on scoped OS threads, 39 wrong landings in 20,000 tries, every one at exactly
  the value the review predicted; the shipped test runs 5,000 iterations in
  about a second and failed 12 times before the fix. And **the stronger case
  was the one nobody had named** - an undo and a redo colliding on the *same*
  step, where the undo's claim moves the cursor onto the step the redo then
  reads and neither has written its inverse back. That one is fully
  deterministic, because `run_note_work`'s `spawn_blocking` is a real yield, and
  it put one note in the file twice.

- **A refused note edit is unreproduced from a browser, and that is a property
  of the suite.** `EditNotes` answers whether the edit was taken as of
  2026-09-06, and the three refusals - a take still being written, a part that
  is not there, a file that would not read - are none of them reachable through
  the piano roll: `crates/e2e` runs livemix `without_audio` and so records
  nothing, importing is the only way a take gets onto a lane, and the roll never
  sends a part it is not drawing. The reproduction that exists is
  `web::tests::a_rolling_midi_take_refuses_an_edit`, which stages the rolling
  take and asks through the handler - which is where the answer used to be
  dropped. Recorded so the next reader does not go looking for a browser test
  that cannot be written.

- **A ring-full rewinding `read_to` was not closed by fixing the two defects
  above it**, 2026-09-05, which is why the four MIDI playback tests are worth
  their space. Fixing the ordering narrowed the duplicate to one boundary frame
  and fixing the mute removed the backlog that would have triggered it, and the
  residual was still a note-on written twice with one note-off to its name. It
  took 16,000 messages in one window to show, and it showed.

- **The cursor-clobber window is narrower than the review said, and what is left
  of it is unreproduced.** Worked through 2026-09-05: for two *undos* the failure
  path's `at = index + 1` writes the same value the surviving claim wrote, so it
  is a no-op, and serializing removed the undo-versus-undo case outright. The
  residual is a failed apply racing a concurrent `remember()` - a browser edit
  landing between a claim and a failure. **Deliberately not fixed**: it would
  have meant a compare-and-set guarding a case nobody has made happen, and an
  undemonstrated fix on this path is how the last one got its own item. Recorded
  so the next reader knows the window was measured rather than missed.

- **`git diff main...branch` answers "what happened here", not "what would it
  bring".** Three dots show what happened *on the branch since it diverged*,
  both sides' work included, so a branch that only rebased reads as if it
  **added** something. Two dots show the bring. Learned 2026-09-03 while
  mapping the conflicts of a branch about to be deleted; recorded so it is not
  paid for again.

- **The routing matrix's *Fbk* filter is live, and only looks dead.** Checked
  2026-09-03 after it was reported. It is
  `RoutingKind::Control(Direction::Output)`, toggled through `Msg::ToggleKind` in
  `Routing::filters` and read by `Routing::axis`'s `port_run` closure to gate
  which feedback-output rows draw, and
  `a_kind_the_bar_does_not_offer_is_not_drawn_and_is_not_rewritten` covers it.
  **What makes it look dead is that `offered(RoutingAxis::To, mouth)` is always
  false**, so the toggle never renders on the `To` axis - only on
  `From`. Whether that asymmetry is right is a question about the bar, not
  evidence the filter does nothing.

- **MCU decoding is browser-side only, and that is right today.**
  `api::MidiEvent` carries raw bytes and no protocol; the decode happens in the
  traffic window against the controller's configured protocol, which deliberately
  avoided a wire change. A seam to know about, not a defect - if anything outside
  the browser ever needs the named control (`livemixctl`, the log, a surface
  view) it will want the decode on the server or the protocol on the event.
- **Builds are slow, and the user has said to leave it alone.** Recorded so it is
  not rediscovered. Measured on this machine, 16 cores, warm target:

  | build | time | CPU |
  |---|---|---|
  | wasm frontend, release as configured | 2m53s | 106% |
  | same, `lto=false` + `codegen-units=16` | 2m06s | 330% |
  | same, and `opt-level=1` | 1m50s | 275% |
  | native `livemix`, release, one-line change | 3m21s | 181% |

  **The explanation recorded beside this table is now stale**, checked
  2026-09-02: it said `[profile.release]` sets `lto = "thin"` and
  `codegen-units = 1`, and that this applies to every release build including the
  wasm frontend, which gets nothing from it. The root `Cargo.toml` has no
  `[profile.release]` at all - only `[profile.release-lto]`, which inherits from
  release and sets those two. So either the profile was moved and the numbers
  above were taken against the old one, or the frontend is built with
  `--profile release-lto` somewhere and that is where to look. **The measurement
  is worth keeping; the reason under it needs re-establishing before anybody acts
  on it.** Not measured either way: whether relaxing `codegen-units` costs
  anything on the realtime path, which is the question that would decide it.
