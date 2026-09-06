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

- [ ] **`Voice` ignores the sample rate its `reconfigure` is handed**, exactly as
  `Pitch` did. It is built on the same `Shift`, `Shift::tail(rate)` now exists,
  and it is one line from being right. **The premise that made this hard was
  false**: `Plugin::reconfigure` has always taken `&Ctx` with the rate on it -
  both plugins simply wrote `_: &Ctx`. Do not repeat the belief that the
  signature needs widening; it was in a brief and it was wrong.

- [ ] **A removed channel leaves its `midi-watch` row behind.** Not new with
  buses - retiring a port has always forgotten the monitor source and left the
  stored key, so the watch list can name something that is gone. Harmless and
  pre-existing; found 2026-09-06 while widening the key.

- [ ] **`MixConfig::shown` and every `by_default` argument are dead weight now.**
  Nothing is hidden by default any more, so the departure-from-a-default
  machinery - `shown` beside `hidden`, and the `by_default` threaded through
  `shows`, `with_shown` and `set_shown` - has one live half. Left alone by the
  device work because `MixConfig` is a **stored** shape and narrowing it was
  outside that brief. Whoever takes it answers for views stored under the old
  shape.

- [ ] **A DCA's carries is summed on the browser side, not published by the
  desk.** `dca_carries` in `strip.rs` unions the published `carries` of a DCA's
  targets. Every input to that union is a desk-computed fact, so nothing is
  being guessed - but it is the one channel whose answer is not published, and a
  `DcaUpdatedEvent` field would need a recompute fan-out whenever any target's
  answer or assignment moved. Recorded as a decision, not an oversight.

  **The consequence has been looked at and is closed.** An unassigned DCA greys
  and draws no meter, which was checked in a browser on 2026-09-06; the strip
  keeps its level rather than growing a note readout (`9baf55e9`), the control
  surface answers from the same `dca_carries` rather than a constant
  (`98fe3b53`), and the greyed meter says why (`f010d750`). What is left here is
  only the publishing question.

- [ ] **`./win-build.sh -c` has not run since `PortChannel` gained a field, and
  there is now unverified Windows code behind it.** The WASAPI backend is
  `cfg(windows)` and nothing in the Linux sweep compiles it, so a `mixer::` type
  change is exactly what it would catch. Wants the worktree `WIN_MOUNT`.

  **`6159a028` added a `refresh_feeds` call to `Control::rebind`, a
  `publish_carries` call beside it, and a whole new `cfg(windows)` test
  (`a_rebind_settles_what_an_output_strip_carries`) that has never been
  compiled, let alone run.** The worker had no Windows target and `win-build.sh`
  timed out on the `win11` guest. Every symbol it names was checked to exist
  with the right visibility from the Linux side - `port_carries_changed`,
  `publish_carries`, `mixer::entry`, `PortIndex::new`, `refresh_feeds` - so this
  is a real gap rather than a likely break, but it is the first thing to run
  when a Windows target is next available.

### A tap that records audio, notes, or both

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

Landed 2026-09-06. The crux it had to settle is recorded in `AGENTS.md` under
*A synthesizer converts a kind, and a bus is still the adapter*: the rule did not
widen, because a bus already holds both kinds and converting there is the bus
adapting.

**Four things the synth does not do, named by the worker rather than found
later.** All are honest scope rather than gaps, and none blocks it.

- [ ] **Bend, aftertouch and the sustain pedal are not read.** Note on and off
  are, note-on at zero velocity included, and CC 120/123. Bend wants a
  bend-range parameter, which the recommended set deliberately has not got -
  this is the item's own "second pass".
- [ ] **It is omni: the MIDI channel is ignored**, there being no channel filter
  parameter.
- [ ] **A notes-only bus is offered every plugin in the picker**, most of which
  do nothing until a synth is in front of them. Honest, but filtering that list
  to note-driven plugins on such a strip would be kinder.
- [ ] **No browser coverage exists and none can.** `crates/e2e` builds livemix
  `without_audio` and cannot see this path at all, so the whole of the proof is
  8 rig tests in `mixer/tests.rs` and 11 plugin-level ones. Recorded so the
  absence reads as a fact about the harness rather than as an omission.

### A piano roll editor under the tracks list

Landed 2026-09-06. What follows is what it left, not what it did.

**The constraint that shaped it, worth knowing before touching either box**:
every note gesture reads the pointer as a fraction across the ruler, and the
ruler lives in the *list*. So the pane's roll column has to equal the list's
timeline column to the pixel, or every drag is scaled wrong and a drawn note
lands away from the pointer. Both boxes reserve a scrollbar gutter and a test
measures it.

- [ ] **Double-clicking a track with no MIDI takes does nothing at all.** The
  menu entry only appears for MIDI lanes, so there is an honest route in and
  this is not a dead end - but a gesture that silently does nothing is the exact
  shape of the report that opened 2026-09-06, where a switch appeared not to
  work. **Recommended**: open the pane anyway on an empty roll, since drawing a
  note into one is already a supported gesture and an empty editor says what
  silence cannot.

- [ ] **The seam position is not stored and resets on reload.** `TracksConfig`
  is a **stored** shape and widening it was outside the brief. Whoever takes it
  answers for configs written before the field.

- [ ] **Quantize moves note starts only, never lengths.** Deliberate and worth a
  second look: a note dragged onto the grid at its head and left ragged at its
  tail is the usual complaint about a half-quantize.

- [ ] **A take dragged in the list is drawn at its stored place in the pane**,
  so the two are out of register for the length of the drag. Cosmetic, and only
  while a pointer is down.

### The look

**From the visual reviews of 2026-09-05 and 2026-09-06**, both of which ran the
suite with `E2E_SHOTS` and traced every claim back to the rule that produced it.
The first used `fable` subagents to read the frames; later runs do not - see the
standing task. **Three screenshot sets, all under
`/home/me/.claude/jobs/febefd45/tmp/`**: `shots/` (108, 2026-09-05),
`shots2/` (168, light) and `shots-dark/` (169, the first dark capture there has
ever been). Open the frame an item names before picking it up.

**The standard is the user's, given 2026-09-05**: *a modern and subtle look and
feel; a work space that is simple and efficient and non-intrusive.* Saturated
colour is a signal and is kept for things that are signals; contrast is spent
where meaning lives; one idea is drawn one way in both places it appears.

- [ ] **A knob's face no longer fades behind its range ring, and a browser test
  is red saying so.** **A regression from `ce800191`, landed 2026-09-06.** That
  commit anchored the rotary fill at the detent and in doing so deleted
  `opacity: calc(0.45 + (var(--rotary-level, 0) * 0.55))` from
  `.rotary-dial::before`. **Nothing replaced it and no dedicated fade exists** -
  `--rotary-level` is now set nowhere in the tree, and `_range_strip.scss` has
  no rule that dims the dial. `midi::a_knobs_range_is_edited_on_a_ring_around_it`
  reads that exact opacity and fails with *the knob's face is not fading at all
  (1)*, in both a light and a dark run. Two reviewers independently read
  `midi-range-editing.png` and `midi-range-strip.png` as showing no range at
  all, so **this is a visual regression and not only a test's incidental
  assumption**. The lead's sweep excluded `e2e` and did not see it. The fix
  wants a fade scoped to the range-editing state rather than the old
  always-on level opacity, which is what the detent work was right to remove.

- [ ] **A knob's unfilled travel is invisible in light and visible in dark.**
  `.rotary-dial::before` paints the cap `$raised-high-color` at 68% straight
  over a track of `$sunken-deep-color` at 69%, with nothing between them. In
  `@mixin light` those two tokens are `#dbe1ea` and `#dae0e9` - **one unit per
  channel, a measured contrast of 1.009** - so the ring's extent is not drawn at
  all and only the filled arc shows; in dark they are `#4b4d50` against
  `#17181b` at 3.0 and it reads. This is *two greys three percent apart* at its
  limit. A full pairwise sweep of both token tables found no other pair under
  1.03 that also lands on one element. `detent-knob-above-zero.png` in both
  sets.

- [ ] **The bipolar fill anchored at the detent did not reach the third
  control.** `ce800191` fixed `<slider>` and `.rotary`; it did not reach
  `<input type="range">`. `config::trim_control` renders the strip's **Input
  trim** as a raw `input.form-range-input` over `gain::TRIM_MIN` `-240` to
  `TRIM_MAX` `+240` - dead bipolar, unity at 0 - so at **0.0 dB the track is
  half filled** in `$primary-color`, through `::-moz-range-progress` on Firefox
  and `accent-color` on WebKit. `strip-menu.png` shows the same trim drawn
  correctly as a `.rotary` with no fill at unity, **so one value is drawn two
  ways in two windows**. `settings::db_range` is the other user of that element
  and is unipolar, where fill-from-left is right - this is not a blanket problem
  with the element.

- [ ] **A silent channel wears a green plate while the meter beside it
  deliberately wears nothing.** `meter::peak_band` returns `"under"` for
  anything below headroom, `-inf` included, and `.strip-cell > column >
  readout.under` is `@include block-variant($success-color)`. Measured
  `(191,214,190)` on all six strips in `desk-in-daylight.png`. **`aa617a37`
  already made the meter say nothing at silence**; the readout under it still
  says green, so two drawings of one fact sit side by side on every strip and
  disagree - and the green is on the strip that is doing nothing, which is
  *saturated colour is a signal* read backwards.

- [ ] **Pre-fader against post-fader is drawn at three strengths by two
  different mechanisms.** Separate from the parked red-green-hue item, which is
  about the hue: this is about the strength, and one class carries it.
  `chain-slot.pre-fader` is `theme.alpha($danger-color, 8%)` and hovers to 18%;
  `.chain.adding chain-drop.pre-fader` is `alpha(..., 25%)` hovering to 50%;
  `.matrix .matrix-cell > chain-slot.pre-fader` is
  `theme.wash($danger-color, 22%, $background-color)`. `alpha()` is a
  translucent film and `wash()` an opaque mix, so the same class is roughly 8%
  on a strip and 22% in a matrix cell, by two different means, for one signal.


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

- [ ] **`$text-base` is the token that means several sizes, and it is the one
  whose name says it does not.** Measured 2026-09-06, and **the item this
  replaces was wrong on two of its three claims**: the scale sits on *two* px
  bases, not three, and `$text-note` and `$text-row` never appear inside one
  `menu`. `$text-sm` meaning a menu size and a strip size is two sizes and is
  the documented design working.

  What is real: **the list of sizing containers is short by at least three.**
  `.filter-bar`, `.plugin-editor` (both `$text-detail`) and `menu-item`
  (`$text-row`) each set a size and contain further sized rules, so `$text-base`
  resolves to 18px, 12px, 14.4px or 16.2px depending on where it is written.
  Two consequences found with it: **`.matrix-filter-name` is a no-op** - it
  writes `$text-base`, which is `1em`, inside `.filter-bar` with nothing between
  them that sets a size - and **`menu-hint` writes `$text-row` inside
  `menu-item`, which also writes `$text-row`**, compounding to 0.81 of the menu.
  Legal under the rule as written, and still a place where reading the rule does
  not tell you the size.

- [ ] **A red-green eye loses a fact about signal flow.** Pre-fader against
  post-fader is `$danger` against `$success` **and nothing else** - no glyph, no
  position, no label - in `chain-drop`, `chain-slot`, and
  `.matrix .matrix-cell > chain-slot`. This is the one place on the desk where
  hue alone carries something a person needs. `.dsp-chart-column`'s bands and
  `.rotary.warn`/`.hot` are hue-only too, though the rotary's pointer angle still
  carries the value. **Leave the matrix's connected/off/impossible alone** - that
  one is carried by glyph shape and survives intact.

- [ ] **Motion disagrees with itself, and one cue animates to nothing.**
  `@keyframes control-learning` takes its 1px outline to `transparent` at 50%, so
  **for half of every cycle nothing says the desk is waiting for you** -
  `midi-learning.png` caught it mid-cycle showing no indication at all. The three
  attention animations also disagree: `record-pulse` and `control-learning` are
  1.4s ease-in-out, `toolbar-solo-blink` is 1s `steps(1, end)`, a hard flash and
  the loudest motion on the desk.

- [ ] **One idea, drawn twice or more - what is left after the three that were
  unambiguous.** `.bus-token`, the manual's search highlight and the four "drop
  here" recipes landed 2026-09-06 (`31d7593b`). Each of the five below was
  measured and left with a reason, so **none is a straight defect and each wants
  a decision rather than a sweep**:

  - **The three triads are two.** `$plot-success/warning/danger` were already
    collapsed by `19894083`, so the item's own example is gone. What is left is
    `$meter-under/warn/over` - fixed hex, no theme - and that looks deliberate:
    a meter segment is a lamp read against an unlit ground, and `$success-color`
    in light is `#2b7526`, which on a lit meter would read as unlit. **The
    recommendation is to move them into `_theme.scss` with the same value in
    both themes**, so the file says they are theme-independent on purpose rather
    than leaving them looking like an oversight beside `$meter-unlit-color`,
    which is a theme token.
  - **The two tabs are one class doing two jobs.** `.tab` outside
    `.window-tabs` has exactly one user: the settings page's section picker, an
    `aria-haspopup="menu"` dropdown button with a chevron. So the overrides
    exist to undo button dressing on a draggable tab, and unifying the drawing
    would make the picker look draggable or the tabs look like buttons. **The
    real fix is for the settings picker to stop wearing `tab`**, which is a
    `.rs` rename plus a `classes.rs` allowance and bigger than a stylesheet
    item.
  - **The three swatches are two ideas at three sizes.** `.swatch` marks an
    entity's identity colour; `.dsp-legend-swatch` and `.rta-swatch` both mark a
    series in a plot and are one idea at two sizes, one of them a fixed pixel
    beside text that scales. **Collapse the two plot legends onto one em size
    and leave `.swatch` alone** - folding the port dot in would change the
    desk's identity marker everywhere.
  - **`block.solo` and `block.solo-safe` already differ by shape** - an S
    against a lock - which is the argument used to leave the matrix's
    connected/off/impossible alone. `block.solo-safe` only ever appears on a
    control surface, never on a strip, so the two are never seen side by side.
    **Leave it.**

- [ ] **Two places where a long name starves what the page is for.**
  `.data-table`'s key column is `auto` and unbounded, so one long window id
  renders every value as four characters on `raw-page.png` - a page that exists
  to show those values. And `.group-title` is the only monospace heading in the
  application, inside a `width: 0; min-width: 100%` box, so **"Buses" renders
  "B…" over a one-strip group with 800px of empty mixer beside it**. That one is
  not the rig: the window is 1265px wide.

### What the adversarial review of 2026-09-06 found

**Read against `ba9cdead..ca3e6bdc`, 215 commits.** The reviewer marked its own
attribution and it is kept here, because it says how much a finding has been
looked at: **[traced]** it read itself, **[relayed, verified]** a subagent
claimed and it checked, **[relayed]** a subagent claimed and it did not. It
spawned four `Explore` subagents against instructions and said so; they were
read-only and the worktree was clean, and the attribution exists because of it.

**The lead verified findings 1 and the mechanism under it end to end.** The rest
are as the reviewer left them.

- [ ] **A bus output set against a port that is gone takes the daemon down.**
  **[relayed, verified; lead re-verified in full]** `a12d8ec5` deleted
  `if !self.signals_agree(...) { return; }` from `set_bus_output_channels` and
  `set_bus_input_channels`. Only the crossed-signal half needed to go:
  `signals_agree` also refused a port that does not exist, because `port_signal`
  answers `None` for one. `signals_agree` is now gone from the tree entirely.
  **The asymmetry is visible in `db.rs` itself** - the `Key::PortOutput` arm
  still carries `if !ports.contains_key(&to) { return; }` and the
  `Key::BusOutput` arm three lines above it has no equivalent.
  **State**: a browser more than one `FLUSH_INTERVAL` stale - a backgrounded or
  reconnecting tab - clicks a bus-output cell for a port already removed and
  persisted. Also deterministic for a port added and removed inside one flush
  window, since `Pending` keeps one tense per key.
  **Wrong answer**: `INSERT INTO bus_output_links` runs against
  `to_port INTEGER NOT NULL REFERENCES ports (id)` with
  `PRAGMA foreign_keys = ON`; the insert fails, `apply_ops` rolls the whole
  batch back, and `application.rs`'s loop does
  `db.flush(&client).await.context("persisting configuration")?` - **the daemon
  exits, live audio stops, every browser goes with it, and every other change in
  that batch is lost.** All five links checked by the lead: the missing guard,
  the surviving one beside it, the foreign key, the pragma, and the `?`.
  *Note*: the same-window delete-then-click ordering is survivable - `resolve`
  emits `Present` before `Removed` - so the crash needs the row already absent.

- [ ] **The synthesizer's phase does not wrap above the sample rate, and the
  default waveform blows up.** **[traced]** `transpose = octave*12 +
  detune/100` reaches +49 semitones and `note_hz(note + transpose)` is never
  clamped, while `Synth::oscillator` wraps with a single `if phase >= 1.0 {
  phase -= 1.0 }` - so any `increment > 1.0` grows without bound.
  **State**: octave +4 and any note >= 102 at 48 kHz (>= 100 at 44.1 kHz). Note
  108 is the top key of an 88-key piano.
  **Wrong answer**: simulated with the exact code at note 108 / +4 octaves,
  **saw is -7.9e4 after 1000 samples and -1.85e8 after one second**, still
  growing, summed straight into the bus scratch by `add_ramp`. **SAW is the
  descriptor default.** SQUARE grows linearly; TRIANGLE and SINE only alias.
  `generator.rs` has the identical wrap and is safe only because its frequency
  is descriptor-capped - **the synth is the first oscillator whose pitch is
  not.** No test in `synth.rs` touches `OCTAVE`, `DETUNE` or `transpose`.

- [ ] **`capture_notes` never back-dates its take, so the head of every MIDI
  take is dropped.** **[relayed, verified]** `capture_audio` opens at
  `position.saturating_sub(available / width)`; `capture_notes` opens at
  `position` flat and then drops every message with
  `message.frame.checked_sub(take.at)`. The audio thread stamps from the moment
  `Captures::poll` sees armed, the disk side opens on a 250 ms tick, so
  **0-250 ms at the head of every MIDI take is gone** - and gone asymmetrically:
  a note struck inside the window and released after loses its note-on and keeps
  its note-off, so `Take::paired` finds a release with no strike and the note
  vanishes. On a lane taking both, **one pass produces two takes at different
  places on the same lane.** `arming_during_a_pass_opens_a_take_there` pins the
  audio side; there is no MIDI analogue.

- [ ] **A lane on a bus writes an empty take of the kind it did not record,
  every pass.** **[relayed, verified]** `TrackTarget::Bus { .. } => (true,
  true)` unconditionally, and `refresh_tracks` intersects it with the lane's
  `TrackCapture` but **not with the bus's `Carries`, which `refresh_feeds`
  computes right next door.** Arm a lane on an audio-only bus and roll: you get
  the WAV plus a `.lmid`, a `Recording` row and a `Snippet` holding zero
  messages; on a notes-only bus, a WAV of pure silence. Two takes stacked at the
  same frame after every pass. `finish_take` does not drop an empty take and
  `reap` will not collect it because a snippet names it. **The reviewer's own
  recommendation**: intersect `offers` with the bus's `Carries` in
  `refresh_tracks`, where the answer is already in hand.

- [ ] **A lane that goes away, or stops carrying notes, never finishes what it
  left sounding.** **[relayed, verified]** `sounding` is released only inside
  `Playback::poll_events`, which `poll` calls only `if track.notes`, and
  `Playbacks::want` ends `self.tracks = kept`, dropping the `Playback` and its
  `Notes` together. Three browser-reachable routes: delete the lane mid-note;
  re-point its feed from a MIDI bus to an audio port, which makes the release
  path unreachable for ever; re-point from bus A to bus B. **This is the exact
  hazard `remove_port`/`remove_bus` were reworked for in this range** - they
  hand trackers to `midi_pending` with the comment *a tracker left behind is
  worse*. A lane has no equivalent hand-off.

- [ ] **The bridge keeps a strike queue whose writing end has been replaced.**
  **[relayed, verified]** `Bridge::reconcile_feeds`'s
  `match (self.inject.take(), struck)` first arm carries the standing receiver
  across unconditionally, and `Receiver` has no `has_writer`. Double-click the
  virtual instrument switch so `false` and `true` land in one drain: the bridge
  keeps an orphaned receiver, every later key press mints a sender it will never
  take, and **the keyboard is silent with the switch on and the rule matching,
  until restart.** The whole take/carry-across block is unexercised - every
  `mixer/tests.rs` test calls `rig.inject` by hand.

- [ ] **Four faults in the piano roll's editing gestures.** **[relayed, mostly
  verified]** All four are live and visible.
  - **`quantize` duplicates a note that spans a razor cut** and pins the copy at
    the cut. `cut_snippet` makes two snippets sharing one recording and the
    server filter is an overlap test, so a straddling note is returned for both
    parts; `quantize` sends one edit per part and the tail part's
    `note.at.saturating_sub(offset)` collapses to 0. Undo only takes back the
    second edit.
  - **`quantize` shortens notes its own doc promises not to touch.** The doc
    says *only where a note starts is moved*; the code writes
    `len: note.len.min(last.saturating_sub(want))`. Hits any note whose end
    reaches the part end - which is what `Take::paired` gives a recording
    stopped mid-note. `quantize_puts_the_notes_on_the_grid...` only reads
    `data-at`.
  - **Dragging a note's head past its tail drags the tail with it.**
    `Nudge::applied` clamps `at` and `len` independently. Head at 1000 len 100
    dragged +500 gives `at 1500, len 1` - the untouched tail moved. Dragged left
    off the start, `len` becomes 5100. `a_drag_is_held_to_what_a_note_can_be`
    uses a `Nudge` shape no grab produces and **would pass with the coupling
    removed entirely.**
  - **`quantize` with nothing picked moves takes the pane is not showing**,
    against its own doc: `editor_takes` filters off-window takes and `quantize`
    iterates `track.snippets.values()` unfiltered.

- [ ] **Deleting the track the piano-roll editor is open on strands half the
  window.** **[relayed, verified]** `Msg::Changed` reaps thirteen fields and
  **not `editing`**; the only `self.editing = None` in the crate is the close
  toggle. `Tracks::editor` then bails and draws nothing - no `Split`, no close
  button - while `lanes_style` still asks `self.editing.is_some()` and pins the
  lanes at `flex: 0 1 50%`. **The bottom half is permanently blank with no
  gesture on screen that gives it back.**

- [ ] **Undo of a note edit reports a failed file rewrite as a step taken.**
  **[relayed, verified]** `run_all_note_work`'s result is discarded, then
  `*held = back`, `mark_history_dirty()` and `return true` run unconditionally.
  `run_note_work` returns `None` on a missing recording row, a non-`.lmid` file,
  an unset tracks directory, or any IO error. The cursor moves, no
  `RecordingUpdated` goes out, every browser still draws the old notes - and a
  redo then writes two note-ons for one channel/pitch/frame, which `Take::paired`
  reads as a zero-length note plus one running to the take end. Relatedly
  `apply_undo` builds the inverse from the *request*, contradicting
  `run_note_work`'s doc that it is built from the answer.

- [ ] **Publishing what a channel carries rewrites the configuration database.**
  **[relayed, verified]** `set_port_carries`/`set_bus_carries` reach
  `notify_observers`, which skips only audio-backend clients - so the
  persistence client gets `PortUpdated` on every carries change, `port_ops`
  rewrites the whole row plus every config row, and the flush timer arms.
  **`Carries` is not a stored field** and both doc comments say *held here so
  the surface can be told* without mentioning the write. A slow-enumerating USB
  interface or a flapping peer link writes the same bytes to disk per flap.

- [ ] **`sync_lanes` reads the formats and claims the ends under two separate
  locks.** **[relayed, verified structurally]** `exchange.formats(track_id)`
  then `claim_disk(track_id)`, with the `Lane` stamped from the first. If
  `provision` lands between them - any change to a lane's capture setting,
  target, feed, width or rate - the new `Lane` carries old formats and new ends;
  next tick removes it and the fresh lane's `claim_disk` returns
  `DiskEnds::default()` because ends are handed out once. **That lane records
  nothing and plays nothing back, silently, for the rest of the process.**
  Narrow, traced not reproduced. The two want to be one call under one lock.

- [ ] **`Synth::reconfigure` cuts a sounding voice instead of letting go of it,
  and says otherwise.** **[traced]** The comment says a voice past the new count
  *is let go of here*; the code is `*voice = Voice::default()` - idle, envelope
  0, in one sample. Hold eight notes, lower the count to four: an audible click,
  on a plugin whose `Voice::strike` goes to trouble to avoid exactly that.

- [ ] **`Port::remove_config` answers "did the value change", not "can this be
  forgotten".** **[relayed, not verified]** `ConfigField::Virtual =>
  core::mem::take(&mut self.virtual_instrument)` returns the previous flag, so
  for any boolean field **the `false` rows are exactly the ones it refuses to
  clean up** - `PortConfigRemoved` never fires, the row stays on disk
  permanently and unreachable.

- [ ] **Two virtual-instrument faults on the way in and out.** **[relayed;
  the first verified]** Turning the device off **swallows the releases for keys
  still held** - `virtual_note` returns early on `!enabled` and
  `set_virtual_instrument(false)` clears the config first, so key-up is dropped;
  every other way a MIDI source goes away in this range grew a release path. The
  reviewer could not prove the hung note, only the swallow. And **strikes played
  before the device is routed fire in one block with their note-offs
  discarded**: with no rule the receiver stays parked, the ring fills, and
  `Sender::send` drops the newest - so the note-ons survive and the note-offs do
  not. That is the natural order, since the keyboard page works before routing.

- [ ] **Two comments now false, and two tests that prove nothing.** **[mixed]**
  `quantize_button`'s *nothing on screen can reach that state today* is false -
  `grid_menu.rs` draws `grid-off`, one click, first item in the menu.
  `edit_notes`'s *refuses rather than opening an empty pane* is contradicted by
  `Tracks::editor`'s own `note-editor-empty` branch.
  `the_migration_does_not_run_twice` still passes with its guard deleted,
  because `cb90ed2b` made its premise false. And `mixer/capture.rs`'s module doc
  names `[Captures::is_empty]`, which **does not exist anywhere in the crate** -
  an unresolved intra-doc link.

## New tasks

**The intake.** Provided as written - by the user, or by an investigation
running alongside - and the lead vets each one and files it under a group above,
or opens a group for it. An entry sits here only until it has been read.

- **Eleven observations from the adversarial review of 2026-09-06**, none with
  a traced failure scenario. Kept as leads rather than work.

  - **`BusData::events` outlives its cycle.** `merge_bus_sources`'s early
    `continue` skips `merge_sources`, the only caller of `events.begin()`, while
    `mix_buses` may still run the bus on `carries.audio` - so a bus that keeps
    audio and stops carrying events hands the chain the same stale batch for
    ever. **In every ordering the reviewer could construct the payload is
    note-offs, which `Synth::note_off` no-ops**, so the invariant is broken and
    the output is not. One-line fix: clear `events` beside `bus.holding = false`.
  - `Synth::oscillator` calls the shared noise generator once per sounding voice
    per frame, so a white or pink patch **gets louder with polyphony**. The doc
    argues this is wanted; the level depending on how many keys are down is
    worth a second look.
  - `Playback::playing` is written every cycle and read nowhere - a dead field
    on a struct the audio thread walks.
  - `GainSampler::sample` builds `self.hosted` under one guard and consumes it
    under another, so a chain removed in between publishes one stale chain-end
    sample. No ordering hazard; nothing is held across.
  - `SharedState::virtual_note` **reads like a check-then-act and is not** - the
    reviewer tried to construct a lost note from concurrent presses and could
    not, because `has_reader` is `Arc::strong_count > 1` and the receiver is
    stored under the same guard. Recorded so the next reader does not redo the
    proof.
  - `Notes::release` pushes up to 16x128+16 note-offs into an `Events` that
    refuses past 1024, then calls `forget()` unconditionally - past 1024
    sounding notes the surplus is dropped *and* forgotten.
  - `play_events` ignores `EventProducer::write`'s return. Infallible today
    given the `free() < wanted` pre-check; a frame whose group exceeded the ring
    would stall the lane permanently with no counter and no log.
  - `PeakWriter` does not clamp its channel count to `MAX_CHANNELS`; every
    shipped caller clamps, so unreachable today.
  - `MeterLevels` gained a field under `#[musli(Binary, packed)]`, where
    `#[musli(default)]` does nothing - a frame-size change, harmless while both
    ends ship together.
  - `note_bus_midi` writes into the same bounded monitor ring as ports with
    `PortId::EMPTY`, so **a busy watched bus evicts port lines**, and
    `forget_midi_source` can never reach a bus's entries.
  - `InjectedDeliveries::carries_events` is a no-op where `RemoteDeliveries`'s
    is not, and `probe.rs` documents that call as what catches a mis-negotiated
    MIDI port.

- **A note starting before its part's offset, and a note dragged past its part's
  end.** **[relayed, not verified]** Two halves of the same missing clamp, both
  from the 2026-09-06 adversarial pass. A straddling note is drawn at a negative
  `left` and clipped by `.tracks-part { overflow: hidden }`, but every gesture
  collapses it to the part start - **alt-sweep the first pixels of a tail take
  and press Delete, and a note in the head take on the other side of the cut
  disappears**; `picked_span` is also wrong by `offset - note.at`. And where
  `draw_note` clamps into the part, `Nudge::applied` does not, so a note dragged
  past the part end is accepted, stops being returned by `want_notes`, and
  cannot be selected, dragged back, deleted or played - only Ctrl-Z recovers it
  and nothing says so. **The parked item is that `draw_note`'s clamp is
  unannounced; this is the opposite half.**

- **Six things the 2026-09-06 visual review saw and did not trace.** Each needs
  somebody to find the rule before it is work. **About a third of these turn out
  to be nothing** - see the `lit()` non-finding under *Not a work item*, which
  two readers were confident about and which measurement killed.

  - **The accent's share of a resting desk.** Every reader led with the amount
    of `$primary` magenta, unprompted. What is checkable is narrow and was not
    finished: the six view-bar toggles and the Settings *On* column are all at
    factory defaults, so the loudest colour on an untouched desk marks nothing
    that departs from a default. Start from `@mixin lit`, its eight call sites,
    and `.btn[aria-pressed='true']`. **This is where the reviewer stopped.**
  - **`block-variant`'s off state inverts between themes.** `sink()` mixes
    toward `--toward-back`, which is black in dark and white in light, so a
    resting `M` is a dark tint in dark and a *pastel* in light - measured
    `(209,158,158)` for `M` and `(143,140,80)` for `S` in
    `desk-in-daylight.png`. Whether a pastel reads as "on" wants a second
    measurement.
  - **The piano-roll keyboard may be drawn inverted** relative to
    `keyboard-two-octaves.png`, dark keys where white keys should be. One
    reader, confident, unverified. **If real it is the largest item here; if it
    is the theme it is nothing.**
  - **The expander's `∞` on the Ratio row, reported clipped by the panel edge**
    in `expander-gate.png` / `expander-ratio.png`. Concrete and quick to check.
    Rule out the 320px dock first.
  - **`plugin-value-field-invalid.png` reported as looking *less* alarming than
    the valid frame.** `_input.scss` has `@include ring($danger-color)` and a
    `.form-mistake-bubble`; whether either lands on that element is unchecked.
  - Two repeats with no tracing: three drawings of "remove", and drop-target
    dashing that wraps the title bar in one frame and the whole window in
    another.

- **The class audit's dead-rule half can be kept green by prose.** Found
  2026-09-06 while dropping `$text-note`. **`.cycle` has no writer**: nothing
  under `crates/web/src` writes `class="cycle"` or `classes!("cycle")`, and the
  rule survives `every_styled_rule_is_written_or_accounted_for` only because
  `mentioned()` reads every double-quoted literal for class-shaped tokens and
  `plugins.rs` carries `title={format!("{}, click to cycle", param.key)}` - the
  word *cycle* in a tooltip is what keeps a dead rule alive. **This is a hole in
  the guard rather than one dead rule**: any stylesheet rule whose name happens
  to appear as a word in any user-facing string is unfalsifiable by that test,
  and the worker notes `.midi-filter` and `.card` look like the same species.
  Worth deciding whether the fallback should require a class-shaped *context*
  rather than a class-shaped token.

- **`.plugin-chain-map` and `.eq-section-title` are now the smallest text in the
  plugin panel**, at 11.52px. `$text-note` was equidistant from `$text-detail`
  and `$text-row` by construction, so "pick the nearest" did not decide them and
  they went down with the other three. Both were read in a screenshot and are
  legible - `M`/`L`/`R` on the chain map, "High pass at 80 Hz" as the section
  title. **If 11.5px is judged too small, `$text-row` is the other equidistant
  answer** and is a one-line change to each. Recorded so it is a decision rather
  than a default.

- **Three raw pixels left in `_tracks.scss`** - `.tracks-ghost-at`'s
  `left: 3px`, `.piano-stem`'s `width: 5px`, and `--editor-velocity: 48px`.
  None is a hit target, so none is covered by the grip argument that took the
  other six onto the scale 2026-09-06. Recorded so the next reader knows they
  were seen and passed over.

- **Three raw `rgba($light-color, ...)` remain**, and two of them are right.
  `_plugins.scss:203` and `:210` are `.eq-handle.off`/`.selected`, which sit on
  `$scrim-color` - a deliberately always-dark token - so `$light-color` is
  correct there. `_rta.scss:190` was not chased.

- **A DCA riding only MIDI channels draws a note readout fed by nothing.**
  `strip::Look`'s `notes_only` is `carries.events && !audio`, true for a DCA
  whose targets are all MIDI ports - so the strip takes `data-signal="midi"` and
  renders `MidiReadout` where its gain readout was. But `StripTarget::Dca(_)`
  samples `SampleSource::None`, so that readout can only ever say idle. The
  reasoning above `readouts` covers the *empty* DCA - events false, so it keeps
  its greyed level, correctly - and not this one. Same family as the surface
  band fixed 2026-09-06 but on the strip side, and it wants a decision about
  what a DCA's readout row should say rather than a mechanical fix. Found
  2026-09-06 by the worker that fixed the surface half.

- **The far synth on a deleted output strip cannot be told, and nothing on this
  side can tell it.** Closed as far as it goes on 2026-09-06 (`8d065a7f`):
  nobody *else* is told in its place, which was the reachable half. The other
  half is not a mixer change. By the time `control::remove_port` runs, the
  bridge has already taken the port out of `output_channels` and off the node,
  so `acquire_outputs` cannot reach it, `ready` is false, and there is no buffer
  to say a note-off through - confirmed empirically, the rig publishes nothing
  on the port after removal. Telling it would mean the strip outliving its
  deletion by a cycle: keeping `output_channels` and the mixer's `OutputPort`
  alive for one more pass so the releases go out, then clearing. **That is a
  bridge ordering change on both platforms.** Worth knowing the shape before
  anybody starts it.

- **`set_format(Output, ...)` does not call `refresh_feeds` and
  `set_format(Input, ...)` does — on PipeWire as well as Windows.** So an output
  port's carries change from a negotiated format waits for the next `settle` on
  both platforms. `6159a028` put a `refresh_feeds` at the end of the Windows
  `rebind`, which covers that path only; the PipeWire between-cycles format
  event still has the asymmetry. Found 2026-09-06 while doing the Windows half
  and left because it was not in the item and is the same shape on both sides.

- **The manual says nothing about the virtual instrument.** The keyboard landed
  2026-09-06 with a window, a switch on the audio page and five browser tests,
  and `crates/web/assets/help/` does not mention it - so the one place a person
  reads *before* finding a thing does not have it. The same shape as the piano
  roll's gap, which `49d60709` closed: a section where the reader already is,
  rather than a page of its own. `60-midi.md` is where an instrument that feeds
  the desk belongs - and **the device work has landed**, so what to describe is
  settled: a switch that offers a device you then name on a channel, which is
  the same sentence `60-midi.md` already writes about hardware. It is no longer
  a switch that makes a channel appear.

- **Three orphaned doc comments in `routing.rs`** — above `struct Effect`,
  `fn head_icon` and `fn filters` — each a truncated paragraph stranded above
  the next item's real doc, and each warning under
  `clippy::empty_line_after_doc_comments`. They look like residue from a
  comment-strip pass. A fourth above `drift` went with the ellipsis on
  2026-09-06; these three were left because deleting somebody else's stranded
  prose is not the same job as deleting your own. Read what each was
  describing before removing it - one of them may be a claim worth keeping
  somewhere real.

- **The plugin panel scrolls sideways at 320px**, which is what clips the `∞`
  chip the visual review saw and could not trace. Found 2026-09-06 while
  regridding the editor. The harness's dock is 320px and is not itself a defect,
  but a panel that scrolls horizontally is one wherever it happens.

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

- **Double-clicking a plugin reading no longer resets the parameter**, because
  the first click opens the field and the field swallows the second. Double-click
  on the slider or the row's name still resets, and both are pinned as of
  2026-09-06 by `the_row_resets_from_its_slider_and_from_its_name`. Confirmed
  wanted by the user; recorded because the behaviour changed, not because
  anything is outstanding.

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

- **`merge_sources` now merges only from a source that carries events**, which
  changed a path nobody was watching: a MIDI lane pointed at an *audio* input
  port routed into a bus used to have its messages forwarded and no longer does.
  That path was already inconsistent - `refresh_feeds` never counted it toward
  the bus's `carries.events`, so it only worked while some other source kept the
  bus merged. Recorded because it changed, not because it was right before.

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
| adversarial | `ca3e6bdc`, 2026-09-06 |
| visual | `ca3e6bdc`, 2026-09-06 |

**Where the 2026-09-06 adversarial pass stopped:**

- **Covered**: the MIDI/bus and `Carries` work, capture and taps, the
  synthesizer, the piano roll, the virtual instrument and MIDI control plane,
  today's event-path fixes, `dsp` dynamics, and the lock/allocation/panic sweeps
  across the whole range.
- **Never reached**: the `data-test` contract sweep - **the reviewer was
  mid-way, its command failed on shell quoting, and it stopped; this is the
  cheapest thing for the next pass to pick up** and is already parked as
  unverified. Also `plugins/pitch.rs` and `shift.rs` DSP correctness (still
  unreviewed from the last pass, a listening job), `sweep/src/colours.rs`,
  `tools/src/main.rs`, `network/`, `peer/`, `spectrum`,
  `tracks/{peaks,import,export}.rs`, whether `TrackCapture` round-trips through
  the DB, and the Windows backend.
- **It ran no build and no tests.** Every finding is from reading.

**Where the 2026-09-06 visual pass stopped**, so the next one starts from its
edges rather than from the top:

- **The dark set is captured and essentially unexamined** - 169 frames in
  `shots-dark/`, the first dark capture there has ever been, and only the knob
  comparison used it. **This is the biggest gap and the best place to start**,
  because it is new evidence nobody has read. Until this pass, every frame any
  review had ever worked from was the light desk: `driver::forced_dark` sets no
  preference unless `E2E_THEME` is set, and the code says so itself.
- Traced in full: both theme token tables, checked pairwise **for
  co-occurrence rather than mere existence**; `_rotary.scss`; `_slider.scss` and
  the `input[type=range]` path; the peak-readout chain; the pre/post recipes;
  `mix::toggles_row`; `_mixins.scss`.
- Opened directly by the reviewer: four frames of 168. The rest it knew only
  through batch reports.
- **Not reached at all**: the tracks and piano-roll area, the plots and
  analysers, the manual, and the settings pages - impressions only, zero
  tracing. Nor the `$text-base` container question, nor any challenge to the
  five parts of *one idea, drawn twice* that were deliberately left, which
  therefore stand as written.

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
already covers. **It reads the frames itself - no `fable` subagents.** The user
ruled them out 2026-09-06: they burn too many tokens for what a first impression
is worth, and the first impression was never the part of this task that carried
the weight. What carries it is that the reviewer **verifies every claim against
the stylesheet before it becomes a finding**: a screenshot tells you something
looks wrong, never why, and anything describing one - a subagent or the reviewer
itself - can be confidently wrong about the cause.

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

- **`crates/locales` is now depended on by nothing.** `api` was the only crate
  in the workspace that named it, and no crate anywhere uses a `locales::` path,
  so the dependency was dropped 2026-09-06. The crate is still built by the
  `crates/*` glob and still regenerated by `tools -- locales` - it is just not
  reached from anything. **Whether it should exist is yours**: it may be a
  generated artifact somebody consults, or it may be dead.

- **Soloing an output port in place silences the whole desk, and that is
  probably not what anybody wanted.** Found 2026-09-06 by probing rather than by
  reading, while checking whether the *event* path's mirror of this was a bug.
  It is not: the mirror is faithful. The audio side is the question.

  `solo.active` goes true for any solo at all, `in_place_dim` then returns the
  dim for every path, and **nothing an output solo does can open a path** - so at
  the default dim of `0.0` every input is dimmed to silence. In cue mode it works
  and is genuinely useful: mix `1.0`, monitor `1.0`.

  `AGENTS.md` claimed the opposite - *"soloing an output does nothing in place"* -
  and has been corrected to say what actually happens. **The question is what it
  should do**: open its own path, be refused in place, or stay as it is and have
  the manual say so. **Deliberately unpinned by a test**, because a guard would
  make the change harder for whoever is told to make it.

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

  A duplicate was committed at `docs/musli-web-bug.md` on `cli-suite-comes-back`.
  **It was merged anyway** on 2026-09-06 (`316be489`), against the decision here,
  and was **removed as a forward edit** the same day once the two copies were
  confirmed byte-identical - **which the user confirmed should stand**. The decision stands: livemix does not carry another
  project's bug report, and two copies drift. If the branch is ever revived, the
  file is what to leave behind.

  **`0.4.9` is out and carries the fix; the workspace moved to it 2026-09-06 and
  compiles.** The upstream source is unambiguous - `Select` gained a
  `socket_recv` flag whose doc says *"a stream which has ended reports
  `Ready(None)` on every poll and registers no waker, so it has to stop being
  polled once it has ended or it masks every arm of `Select` behind it"*, the
  `Output::Recv(None)` arm now sets `socket_recv = false` before
  `begin_closing()` with the note *"or it masks the send and flush arms and
  nothing can ever drain"*, and there is a regression test named
  `ended_stream_drains_outbound`. That is this item's diagnosis, in their words.

  **The workaround stays until the harness says otherwise**, and this is the
  item's own rule rather than caution: `CLOSE_TIMEOUT` is 30 seconds and every
  sequential iteration's process lives under one, so **a clean sequential run
  proves nothing** - the first round was clean and was correctly thrown away.
  What settles it is the 12-way concurrent harness in
  `/home/me/livemix-cli-hang-2026-09-06/`, which found 4 hangs in 897 iterations
  on 0.4.8. Run that against 0.4.9 when the machine is quiet, then drop
  `--exclude cli` and prune this item. Until then it is unconfirmed, not fixed.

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

- **What the 2026-09-06 adversarial pass checked and found clean.** All of it
  the reviewer's own reading, kept so nobody pays for it twice.

  - **No indexing, slicing, `copy_from_slice`, `split_at` or `chunks_exact` was
    added to production code** anywhere in `crates/{livemix,dsp,api,midi,web}`
    in 215 commits. The two raw `[]` added in `plugins/chain.rs` are bounded by
    `MAX_CHANNELS`, which `AGENTS.md` permits. **Worth knowing: the panic-ban
    test greps only six textual operations and sees none of this class.**
  - **No new bound lock pair in production code.** Every new `lock()` in the
    range is test code or a scoped single-lock block that notifies after
    dropping. The documented order is intact.
  - **No new allocation on the audio thread.** `44c80b54` genuinely closed the
    `entry()`/`resize_with` hole - `entry` now appears only in `testing.rs` and
    `audio/control.rs`. `midi_pending` drains a POD payload, so nothing is freed
    in the cycle either.
  - The synth's tail arithmetic is right: `refresh_feeds` arms on the fall of
    `carries.audio` and the count is exactly `ceil(release_frames / duration)`.
  - `Coeffs::design` clamps to `nyquist - 1`. The expander gate change is
    complete - the browser plots through the same `dsp::expander_out_db`.
    `travel.rs`'s `share` guards `span <= 0.0` *before* its `clamp`, so
    `Ord::clamp`'s panic is unreachable; every `Reading` construction is ordered.
  - `MidiMessage::read` gives a zero-velocity note-on `held: false`, so the
    synth cannot be left with a permanently-zero-gain voice. Closed.

- **`lit()` is one treatment, and the frame that looks like two is a trap.**
  Recorded 2026-09-06 because it is what the tracing rule is for. Two readers
  independently saw `All` in the mixer view bar as a dark slate lit state beside
  the magenta eye-toggles - *one idea drawn twice, right next to itself*.
  Sampling the pixels: `All`, `In` and `Toolbar` are all `(176,81,149)`, which
  is exactly `@mixin lit`'s `lift($primary, 20%)` on `#dc65ba`, and
  `mix::toggles_row` renders both runs through one `<Toggle class="toggle-bar">`.
  **There is no defect.** Do not spend a day on it again.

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
