# TODO

Only unfinished work and unresolved decisions belong here. Project rules and
settled design decisions are in `AGENTS.md`; completed work is in Git history.
Prune an item when it lands or is rejected. Add tests with implementation,
especially real processing-cycle tests for audio/MIDI behavior.

Follow `AGENTS.md` for verification and coordination. An agent may `cargo fmt`
what it touched, `cargo check` the affected test targets, and run the single
named tests it added; it must say so.

**An agent may also run its own filtered e2e tests and let the harness build the
frontend it needs.** Granted by the user 2026-09-07: `crates/e2e/src/dist.rs`
runs `trunk build --dist target/e2e-dist` on its own unless `E2E_DIST` is set,
and that build is part of running the test rather than something to ask for.
Leave `E2E_DIST` unset when the point is to test your own frontend changes -
setting it serves a dist somebody else built, which is how a passing browser
test can cover none of your work. **Three concurrent trunk builds is the memory
contention that segfaults `wasm-opt`**, so run e2e once at a settled point
rather than after every edit, and re-run rather than concluding a defect from a
crash in the build itself.

Still not an agent's to start without being asked: a full workspace sweep, an
unfiltered `cargo test -p e2e`, a release build, or an installation. The
2026-09-07 exception for a running development version and a keyboard e2e
regression is spent: both targeted keyboard e2e tests and the live browser check
passed, and their details are in Git history and `AGENTS.md`.

## High priority

Both suites are green. On 2026-09-07 the workspace sweep went from 2251 passed
/ 8 failed to **2271 passed / 2 failed**, and `cargo test -p e2e` from 388 / 13
to **402 passed / 0 failed**. The last two were one upstream defect and are
green as of musli 0.1.6, below; the sweep has not been re-run since, so 2273 is
an expectation and not a measurement.

**The finding worth keeping from that triage.** Every one of the original eight
red unit tests, and all thirteen red browser tests, arrived red with the very
commit that introduced the test, and nothing since had touched them. They were
not decayed tests, and two of the three checkpoint branches landed the same day
also shipped their own new tests failing. The gap is a landing step that never
runs a branch's new test names; `git log -S "<test name>" -- <path>` attributes
one in a second, so this is cheap to check and cheap to prevent.

**And four times that day a confident reading of the source was wrong where a
measurement was right** - the expander's ramp, its ULP arithmetic, the
razor-cut note's identity model, and a port `carries` value that turned out to
have been correct all along while the real defect was a missing
`aria-disabled`. Instrument the value before believing an explanation of it.

**Known flakes, which are not failures.** Under a parallel sweep,
`shared::state::tracks::partial_and_failed_history_results_reach_the_log_reader`
fails and passes in isolation. Three browser tests fail only while something
else is compiling on the same cores - `tracks::a_lane_draws_a_take_of_each_kind`
("nothing has claimed the page yet"),
`tracks::the_roll_stands_in_the_same_column_as_the_timeline` and
`tracks::the_editor_fits_a_narrow_window_without_scrolling_sideways`. All three
passed in the quiet 402/0 runs. Run the suite with nothing else building, and
re-run with `--last-session` before believing a new name.

The stale `keyboard-investigation` worktree and branch were pruned on 2026-09-07,
and `channel-surface` on the same day; both heads were already carried by `main`.

## Routing, MIDI and DSP

- [ ] **Measure Voice Alien/Underwater tails.** Their feedback/all-pass histories
  remain outside the shifting presets' tail fix. Bound audible decay across
  sample rates and sweep positions before choosing a budget. The numeric decay
  is measurable here; the audible half needs the user.
- [ ] **Gate an idle port chain the way a bus tail is gated.** A port carrying a
  synthesizer or a generator is `active` in `Processor::read_inputs` every cycle
  forever, so its chain is walked with no notes down and nothing decaying.
  `BusData::tail` gates the bus side; the port side has no equivalent. This was
  already true of generators and became common on 2026-09-07 when a MIDI-enabled
  channel's own endpoint started feeding its chain. Measure the per-channel cost
  before deciding whether a gate is worth its risk of clipping a tail.

  Include the pitch and voice plugins in whatever gets measured. Since
  2026-09-07 their frequency-shift Hilbert pair is fed on every frame whether
  or not that path is the one being heard, matching the harmonic delay line
  beside it. That is what removed the resync transient when a shift is taken
  up again, and it made clearing the pair on re-entry unnecessary, but it is
  an unconditional per-channel, per-sample cost in the harmonic modes that did
  not pay it before.
- [ ] **Cover a swap redirected to a third mode.** `follow_config` in `pitch.rs`
  and `voice.rs` was rewritten on 2026-09-07 to redirect an in-flight swap, and
  the tests cover falling toward a mode and being sent back to what is still
  playing. Nothing covers being redirected mid-fall to a *third* mode of the
  same family - `TWELVE_TET` falling toward `FREQUENCY`, then asked for
  `HERTZ`. The 2026-09-07 batch review traced it safe by hand, since the engine
  is the same and only the ratio formula differs, but it is untested and hand
  tracing is what measurement has overturned four times here.
- [ ] **Decide what a disabled `Rotary` is.** A browser test
  reads a non-form element's disabled state only from `aria-disabled` - a
  greying CSS class is invisible to it - so an interactive element that carries
  the class alone makes every `enabled()` assertion on it unfalsifiable and
  every `!enabled()` one unsatisfiable. `Block::render` had exactly that gap
  until 2026-09-07, which is why
  `tracks::lane_points_follow_audio_on_their_tap_and_playback_targets` could
  not pass however correct the backend was. `Toggle` was already right. Check
  the rest of the pressable components against both, and pin each with a unit
  test on the rendered tag the way `block.rs` now does. The `unavailable`
  classes in `strip.rs`'s readouts and `control.rs`'s `meters` are display-only
  and out of scope - nothing presses a meter.

  Swept 2026-09-07: `Toggle`, `InlineToggle`, `MenuItem` and `Switch` already
  say it, and the rest of the family has no gated interactivity to misreport.
  **One case is left deliberately.** `Rotary` gates its drag, set and reset
  messages behind `props.disabled` but renders only the `unavailable` class -
  the same shape as the `Block` bug. Adding the attribute alone would be a
  partial fix, because unlike `Slider` it has no keyboard or tabindex story at
  all, so it needs deciding as a control rather than patching as an
  attribute.
- [ ] **Synth MIDI expression:** implement bend with an explicit bend range,
  aftertouch, sustain pedal, and optional MIDI-channel filtering. It is currently
  omni and reads note on/off plus CC 120/123.
- [ ] **A typed number reaches a `NumberField` only when the field is left.**
  Measured in the browser 2026-09-07 against `midi-range-high`: typing a value
  and pressing Enter updates the input and commits nothing; clicking another
  field commits it. Either make Enter commit, or decide deliberately that blur
  is the only commit and say so.

  **It costs a test its meaning either way.**
  `midi::a_mapping_is_told_what_to_listen_for` types into
  `midi-trigger-channel` and then reads the value back off that same input, so
  it asserts that an input holds what was typed into it and nothing about
  whether the mapping ever heard. Fix the test to blur first and assert the
  mapping, whichever way the commit question is settled.
- [ ] **Say how far the synth's band-limiting actually gets.** The Nyquist item
  covered the fundamental, which is what it was scoped to, and a saw or square
  just *under* the limit is still mostly energy above it. `poly_blep` in
  `synth.rs` corrects the discontinuity for saw and square only; **triangle is
  naive and nothing band-limits it at any pitch**. Whether that is audible at a
  playable note is unmeasured - measure before deciding it is a defect.

  Two leads found beside it, neither diagnosed. The generator plugin has the
  same shape of exposure but is bounded out of it: `ParamDesc::hz` caps `freq`
  at 20000 and the wanted rate is 48000, so it can only exceed Nyquist on a
  graph below 40k. And `pitch.rs` can shift a high input above Nyquist, up to
  +12 semitones or +1000 Hz - a shifter's aliasing story is resampled input
  rather than a generated waveform, so it is a different question from this one.
- [ ] **A stale note fetch overwrites an edit that has already landed.** *Dispatched 2026-09-07 to the `roll-editing` worker.*
  User-reported 2026-09-07 as MIDI edits that "quickly snap" back. `Msg::Notes`
  in `tracks.rs` does `self.notes.insert(key, ..)` unconditionally: it never
  checks that the response is the one `asking_notes` is holding for that key.
  `snippet_notes` hands back a request id and `want_notes` stores it, so the
  check is available and simply not made. musli-web spawns a task per request,
  so an older fetch issued before an edit can land after the edit's fetch and
  put the pre-edit notes back. Worse than a flicker: `drawn_notes` already
  records the newest ask, so `want_notes` will not ask again and the stale
  notes can *stay* until something else moves.

  Drop a response whose request is not the outstanding one, the way
  `History::finish` in `midi_monitor.rs` already does for the traffic window -
  the pattern is in the codebase, this call just does not use it. **A browser
  test cannot see this**: e2e serves from a current_thread runtime, so
  responses come back in order there. Pin it with a unit test that delivers two
  responses out of order.

  While in there, check whether an edit is shown before its round trip at all.
  If it is not, some of the "snap" is the note only appearing once the server
  answers, which is a different fix and worth separating from this one.
- [ ] **Open the roll on one take.** *Dispatched 2026-09-07 to the `roll-editing` worker.* User-reported 2026-09-07: right-clicking a
  take should offer "Edit notes" for that take alone. Today the row is on the
  *lane* menu and opens the whole track - `Msg::EditNotes(track_id)` and
  `edit_notes` in `tracks/editor.rs` are keyed by track throughout, and
  `Editing` holds a `track` and nothing narrower. The take menu already exists
  (`take_menu` in `takes.rs`) and is where the row goes. **Opened on a take
  the pane shows that take alone** - user-decided 2026-09-07, over showing the
  whole track scrolled to it. "Edit notes" now means two things depending on
  where it is pressed, so say which in the help text on each.
- [ ] **Make the roll's gestures direct, and drop the tutorial from the menu.** *Dispatched 2026-09-07 to the `roll-editing` worker.*
  User-reported 2026-09-07: the lane menu carries an "INSANE amount of text"
  under Edit notes. That is `NOTE_GESTURES` in `tracks.rs`, six lines rendered
  into the menu, and its own comment says why they are there: "All but the
  velocity lane's stems are held under `alt` or are a double-click, so a hand
  that tries neither meets only the one; the lane's own menu is where they are
  said."

  So the text is a symptom. **Three of the things the user asked for already
  exist and are only unreachable**: zooming out to the whole keyboard
  (`MAX_SPAN` is 128, the full range) is Alt and scroll, sweeping a selection is
  Alt and drag, and moving every picked note together is `send_nudge` and works
  once they are picked. Give them affordances a hand finds - a plain drag on
  empty roll to sweep, a visible zoom control or plain scroll to zoom - and the
  six lines have nothing left to explain. Removing the text without that leaves
  the features stranded, which is worse than the wall.
- [ ] **The roll gets a toolbar of its own.** *Dispatched 2026-09-07 to the
  `roll-editing` worker.* User-reported 2026-09-07: the editor pane should carry
  a bar the way the tracks editor does. That bar is where the hand and paint
  tools below belong, and where Quantize already is, so build the three together
  rather than bolting a picker onto a pane with nowhere to put it. The transport
  bar above the list is the model to follow - `transport.rs` draws the existing
  tool picker - and the pane's bar answers for the pane, not for the list.
- [ ] **Double-clicking a velocity resets it to the default.** *Dispatched 2026-09-07 to
  the `roll-editing` worker.* User-reported 2026-09-07. A double-click on a
  note's stem in the velocity lane puts it back to the default rather than
  needing it dragged there.

  **It resets to the roll's own default, which is 64.** Clarified by the user
  2026-09-07: a reset returns the note to the default, whatever that is, and
  here it is `DRAWN_VELOCITY` in `notes.rs` - `MAX_VELOCITY / 2 + 1`. The 100 in
  the original report is the Keyboard window's `VELOCITY`, a different setting
  for a different surface. **Do not change what a drawn note starts at**:
  drawing still copies the take's last note and falls back to
  `DRAWN_VELOCITY`.
- [ ] **The roll gets a hand tool and a paint tool.** *Dispatched 2026-09-07 to the `roll-editing` worker.* User-reported 2026-09-07:
  the hand does what the roll does today - drag, resize, pick - and the paint
  tool paints notes.

  **The roll gets its own picker** - user-decided 2026-09-07, over one picker
  whose meaning follows the surface. The list keeps its `Hand`/`Cut`/`Paint`,
  which act on takes (`tracks-tool-paint-hint` is "Drag out an empty take to
  play notes into", and `press_paint` makes a take); the roll's toolbar carries
  its own hand and paint, acting on notes. Name the roll's two so a person can
  tell at a glance which surface they are about - two pickers on screen is the
  cost that was accepted.

  **`self.tool` is one field on one component** and the editor pane is part of
  the same tree, so the pane needs a tool of its own rather than reading that
  one.

  **A paint drag lays a run of grid-step notes** - user-decided 2026-09-07, over
  drawing one note as long as the drag. Paint is for a line of them, a hi-hat's
  worth at a time, and overshooting is undone by deleting rather than by
  dragging back. Say what it does when there is no grid to step by.

  Note `draw_note` currently refuses unless the tool is `Hand`, so drawing a
  note is a hand gesture today. Under a paint tool that inverts, and the
  double-click that draws one should keep working under the hand so the change
  takes nothing away.
- [ ] **A key on the roll's keyboard writes a note at the playhead.** *Dispatched 2026-09-07 to the `roll-editing` worker.*
  User-reported 2026-09-07. Pressing a piano key should add a note at the
  playhead in the take being edited, not only sound the pitch. **The note lasts as long as
  the key is held** - user-decided 2026-09-07, over a grid step. The press opens
  a note at the playhead and the release closes it, which needs a time source
  the playhead alone does not give: with the transport stopped it does not move,
  so hold time is wall clock converted at the current tempo, and with it rolling
  the two should agree. Say which you used. Decide what happens when the
  playhead is outside the take being edited. This is a way of entering notes
  rather than an audition, so it belongs with the drawing gestures and wants the
  same undo.
- [ ] **A MIDI take resizes freely.** User-reported 2026-09-07: dragging either
  edge of a MIDI take should just do what the drag says, with no constraint. It
  is clamped in two places today and both have to give.

  - **The client couples the left edge to the material.** `resized` in
    `tracks.rs` pulls `at` and `offset` by the same delta and floors the delta
    at `-offset`, so once `offset` is zero the left edge cannot move left at
    all. Growing leftward means `at` moving while `offset` stays at zero and
    `len` grows, which the current three numbers cannot say - so this is a
    representation question before it is a clamp to delete. The right edge is
    only floored at a length of 1, which is not what the user is hitting.
  - **The server clamps the take to its recording.** `resize_snippet` in
    `state/tracks.rs` does `offset.min(frames)` and `len.min(frames - offset)`
    and drops the edit when the result is empty, so no take can extend past the
    material it was recorded from. For audio that is inherent - there are no
    samples out there. For MIDI it is the defect: a take is a container of notes
    and the empty stretch either side of them is meaningful.

  So the clamp becomes conditional on what the take holds, and playback has to
  answer a take longer than its material by producing nothing there rather than
  by running off the end. Test both edges past the material on a MIDI take, and
  test that an audio take still cannot.

  Keep it consistent with the right-edge item below: a *note* drawn past the end
  of a take is still shortened and said so - that was decided separately, and a
  freely resizing take does not reopen it.
- [ ] **Say so when a drawn note is shortened at a take's right edge.**
  User-decided 2026-09-07, over extending the take and over the silent clamp it
  does today: the note is still cut to fit, and the page says it was. Extending
  was rejected because drawing a note would quietly change the take's length. It
  must not become an invisible note outside the requested part. Keep the message
  proportionate - this happens often enough that a modal or anything that has to
  be dismissed would be worse than the silence it replaces.
- [ ] **Let quantize snap starts and lengths, chosen separately.** User-decided
  2026-09-07: two choices, not one. Snapping starts alone stays available and is
  what it does today; snapping lengths is new; both together is the two turned
  on. Do not fold them into a single press. A length snap has an edge the start
  snap does not - a note shorter than one step must not vanish or become
  negative - so decide what the shortest a snap can leave is, and test it.
- [ ] **A bus should say what it carries the way a port does.** *Dispatched 2026-09-07 to the `channel-carries` worker.* User-reported
  2026-09-07: a bus cannot be given `None` audio channels, and it cannot be told
  to carry MIDI. A port answers two independent questions - a `Kind`, which may
  be `None`, and a `MidiEnabled` flag - and a bus should answer the same two.

  The two controls are gated to ports explicitly in `config.rs`: the layout is
  `<KindSelect ... allow_none={id.port.is_some()} />`, and the whole
  `config-midi-enabled` row is `id.port.map(..)`. Ungating them is the visible
  half and the easy half.

  **The real work is that a bus has a `signal` instead.** `add_bus` takes a
  `Signal`, forces `Kind::Mono` when it is MIDI, and seeds `carries` with
  `Carries::of(signal)` - one of two things, where a port holds two independent
  facts. `buses.rs` then consults `bus.signal` deliberately where a send or a
  bus output "crosses the signals", with reasoning worth reading before touching
  it. So this is a model change: give a bus its own `Kind` and `MidiEnabled`,
  seed its `carries` from `Carries::configured` like a port, and re-express the
  crossing rules in terms of what each side carries rather than what the bus was
  made as. Existing buses have a stored signal that has to keep meaning what it
  meant.

  **A bus carrying nothing is allowed and greys**, user-decided 2026-09-07,
  over refusing to turn the last one off. It stays configurable so something can
  be turned back on, which is the same rule the greying item gives a strip.

  This also settles the bus half of the meter item below: once a bus has a
  `MidiEnabled` of its own, the rule that meters follow what a channel is
  configured to carry applies to buses unchanged.
- [ ] **The Traffic window displays no traffic at all.** *Dispatched
  2026-09-07 to the `traffic-window` worker.* User-reported 2026-09-07, and it
  is not confined to one source: nothing appears for the
  virtual instrument, for a physical device speaking MCU, or for one sending raw
  MIDI, whether the window is opened plain or narrowed to a device from the
  routing window. Treat it as one defect until a measurement splits it.

  **Measured 2026-09-07 and landed on main.**
  `midi::a_message_sent_while_the_window_is_up_arrives_in_it` opens the window
  on a quiet desk, sends on two ports with it up, and sees both lines - run
  against the frontend as it stood before the branch touched it. So everything
  downstream of `Shared::on_midi_message` is in the clear: the ring, the wire,
  the poll cursor and the client gate. It is also the first test anywhere that
  covers traffic arriving *while* the window is open; every other one is handed
  a log seeded before it opened.

  **What is left is one segment no test reaches.** e2e injects live MIDI by
  calling `on_midi_message` directly from `Application::run`'s `midi_live` task,
  so `Processor::drain_ears` and `control::deliver_controllers` are never
  exercised. That is where this now sits. On the running desk, in order:

  - **Read the window's "Listening to" list.** "Nothing to listen to yet" means
    no ear is open and nothing downstream can help: `SharedState::control_ports`
    opens one only for a desk *input* port with a controller joined to it, or
    one explicitly watched.
  - **Read the `Logging` toggle in the same bar.** `midi-log` stored as `0`
    silences every subject at `note_midi`, which is the exact shape of the
    report, and the e2e desk has no such row so no test can see it.
  - **Then instrument `deliver_controllers`** in `audio/control.rs` with a count
    of what `mixer.drain_ears` hands out per cycle.
  - `set_ears` is called from `reconcile_ears` inside a reconcile pass. A
    controller joined to a port *after* startup with no reconcile following
    would leave the ear closed.

  The virtual instrument may still have a second, narrower problem behind this
  one: its strikes go into the inject queue in `virtual_note_with`
  (`virtual_instrument.rs`) and are drained by the cycle, which is a different
  path from the port read the tap sits on. Re-check that only once the window
  shows a physical device, otherwise there is no baseline to compare against.
  Needs a running desk, so it starts with the user or with an explicit
  authorization to build and run one.
- [ ] **Let the keyboard choose the MIDI channel it generates events on.** *Dispatched 2026-09-07 to the `mapping-and-keyboard` worker.*
  User-reported 2026-09-07 and confirmed as the MIDI channel of the generated
  events, not the mixer channel the device is named on. There is no control for
  it anywhere today: the Keyboard window offers octave and velocity only,
  `api::VirtualNoteRequest` carries `note` and `velocity` and no channel, and
  `virtual_note_with` in `virtual_instrument.rs` builds the status bytes
  `0x90`/`0x80`, which is channel 1 and nothing else. Carry the channel through
  the request rather than inferring it anywhere downstream.

  Two things to get right, and one to decide.

  - **A release has to go out on the channel its strike used.** `release` and
    `silence` in `keyboard.rs` send velocity zero with a pitch alone, and `held`
    is a set of pitches. Changing channel with keys down would otherwise leave
    every one of them hung on the old channel. Either `held` carries the channel
    each note struck on, or the window silences what is down before it switches;
    the second is simpler and is a real behaviour, so test it either way.
  - **Nothing downstream filters on channel yet.** The synth is omni - see the
    MIDI expression item above - so a chosen channel changes what the traffic
    window shows and what a mapping can match, and changes nothing audible until
    that filtering exists. Say so in the help text rather than implying it
    routes something.
  - **The setting persists.** User-decided 2026-09-07: the channel comes back
    the next time the window opens. Octave and velocity are component state
    reset to `OPENS_ON` and `VELOCITY` on every open, so the channel does not
    follow them - store it the way the instrument's own enabled flag is stored.


## UI fixes and investigations

Visual findings below retain their evidence, not a claim of fresh visual
verification. The screenshot sets were confirmed present on 2026-09-07 under
`/home/me/.claude/jobs/febefd45/tmp/`: `shots/` (108 frames), `shots2/` (168,
light) and `shots-dark/` (169). Inspect the named frame and trace the current
rule before editing. The user's standard is modern, subtle, efficient and
non-intrusive; use color for meaningful signals. A narrow dock is a valid test
case, not itself a bug.

Note when writing a browser test for a narrow layout: geckodriver here will not
give a window narrower than about 220px of content, which is wider than some
overflow points. `TestDriver::set_style` pins a property inline to reach one
anyway, as `the_glyph_bars_presses_share_width_and_wrap_when_narrow` does - a
test using it proves the rule, not that any real window reaches it.

- [ ] **A strip greys only when it carries nothing by configuration.** *Dispatched 2026-09-07 to the `channel-carries` worker.*
  User-decided 2026-09-07: a strip with no active route must stay configurable,
  because configuring it is what you do *before* the route exists. The selective
  greying stays - it is still per control, and what cannot mean anything is
  still drawn rather than taken away - but the condition becomes the channel's
  own configuration: grey when the audio layout is `None` **and** MIDI is off,
  and not otherwise.

  `Look` in `strip.rs` currently reads `carries` as "what actually reaches the
  channel", and its doc says so in as many words: "a strip with nothing reaching
  it greys until something does". That is the behaviour being replaced, and the
  reasoning attached to it - that a generator in the strip's own chain can
  produce audio the kind does not predict - is the argument the user has
  overruled. Rewrite that doc with the rule rather than leaving it contradicting
  the code.

  This is the same substitution the meter item below makes: read
  `Carries::configured(kind, midi_enabled)` rather than the `carries` the
  backend overwrites through `set_port_carries`. Do the two together or one
  straight after the other; they touch the same fields and would otherwise
  disagree about what a strip is.

  **A DCA never greys at all.** User-decided 2026-09-07: what it rides can
  change at any moment, and setting one up in advance is the point. So a DCA
  stays usable whatever its targets say, and `dca_carries` stops deciding
  whether it is drawn as available - check what else reads it before removing
  it. Buses follow the same configured rule as strips, once they have their own
  `Kind` and `MidiEnabled` from the bus item above.
- [ ] **Meters follow what the channel is configured to carry.** *Dispatched 2026-09-07 to the `channel-carries` worker.* User-decided
  2026-09-07, about the "MIDI meter" row in a strip's settings window and its
  `auto` option. The rule is one sentence and applies both ways: a MIDI band is
  drawn when MIDI is enabled on the channel, an audio band when the channel has
  audio, and there is no setting for either.

  The audio half nearly does this already - `control.rs` fills a strip's
  `Reading` with `audio: port.carries.audio`. The MIDI half is the odd one out:
  `midi: port.midi.draws(port.carries)`, where `api::MidiMeter` is a three-way
  `Auto`/`On`/`Off`. Answer both from `Carries::configured(kind, midi_enabled)`,
  which is already exactly this rule - `audio: kind.channels() != 0`,
  `events: midi_enabled` - and take the setting out: `midi_select.rs`, the
  `config-midi`, `config-midi-hint` and `config-midi-auto`/`-on`/`-off` strings,
  the row in `config.rs` (the `config-midi-enabled` row above it stays; that is
  the endpoint flag and it is what the meter now follows), the `Midi` field's
  reads in `state.rs`, `config.rs` and `shared.rs`, and the `MidiMeter` enum
  with the doc comment that argues for keeping it.

  **This is a real behaviour change, not only a removal.** A port's `carries` is
  seeded from the configuration but then overwritten by the backend through
  `set_port_carries`, so today a band tracks what routing actually delivers -
  "wherever notes reach and not where they only might", as `MidiMeter`'s own
  comment puts it. Afterwards it tracks how the channel is set up: a MIDI-enabled
  channel with nothing arriving shows an idle band, and a band no longer comes
  and goes as routing changes. That is the intent; it is also the thing to look
  at first when it lands, and what the tests should pin.

  **A bus has no `MidiEnabled` to follow yet.** It carries `midi: MidiMeter`
  like a strip but has no endpoint flag of its own - `buses.rs` reads a *port's*
  `midi_enabled` when it needs one. The bus item above gives it one, which
  settles this; if that has not landed, do not let the removal of `Auto` decide
  the bus half by accident.

  Existing desks have a stored value for the field. Ignoring it on read is
  enough, but say so, and do not keep writing back a row that means nothing.

- [ ] **A mapping's settings window jumps to the bottom when it is enabled or *Dispatched 2026-09-07 to the `mapping-and-keyboard` worker.*
  disabled.** User-reported 2026-09-07. The switch is `midi-config-enabled` in
  `midi_mapping_config.rs`, whose `SetEnabled` edits the mapping and lets the
  state event redraw the window. Nothing in that file focuses or scrolls
  anything - it has no `rendered` at all - so the jump comes from something
  around it. The only scroll calls anywhere near are `Inspector::rendered`,
  which is guarded by a one-shot `scroll` flag, and `help.rs`. Find out whether
  `aim` re-arms that flag on a redraw, or whether the redraw drops the element
  the browser was holding scroll against; either would land at the bottom
  without anybody asking for it. Reproduce it in the browser before choosing,
  and cover it with a test that toggles the switch and asserts the scroll
  position is where it was.
- [ ] **Give the mapping range its own widget.** *Dispatched 2026-09-07 to the `mapping-and-keyboard` worker.* User-reported 2026-09-07 as an
  odd, slightly offset yellow border. Traced in the source, not yet seen in the
  browser: `midi_mapping_config.rs` draws `RangeStrip` with `always=true`, which
  makes `armed` permanently true, which keeps the `editing` class on it, which
  in `_range_strip.scss` is `outline: 1px solid $meter-midi-color` with
  `outline-offset: 2px` - a yellow line held two pixels off the shape, and
  `$meter-midi-color` is `#ffe14a`. So the border is the editing affordance of
  an overlay, showing permanently. `range-strip` is `position: absolute` and
  built to lie over a fader or a rotary, taking the whole control while a drag
  is in progress "because the control is inert then anyway" - in the mapping
  form there is no control underneath and nothing to be inert, so both the
  outline and the takeover are meaningless there. A widget of its own for a low
  and a high inside a span, drawn like the rest of the form, is the right shape.
  The two number fields beside it (`midi-range-low`, `midi-range-high`) and the
  invert and whole-range presses are part of the same control and should be
  designed with it, not left around a new strip.
- [ ] **Unify pre/post-fader strength and add a non-hue cue.** The strip,
  chain-drop and routing-matrix treatments use different alpha/wash strengths;
  red/green alone distinguishes signal flow. Keep the matrix's existing
  connected/off/impossible glyph distinctions.
- [ ] **Trace remaining visual observations before treating them as defects:**

  - Resting/default magenta toggles may dominate the desk; inspect `lit()`
    and pressed buttons. The alleged different “All” toggle color was disproved.
  - Off-state `block-variant` pastels may read as active in light theme.
  - Piano-roll key coloring may differ from the virtual keyboard; unverified.
  - Remove icons and drop-target boundaries may express one action differently.
  - Window titles may wrap beyond fixed title height (`transfer-meters.png`).
  - “Minilab3: MCL” may clip without ellipsis (`routing-output-feeds.png`).
  - Settings backgrounds may use indistinguishable nearby colors.
  - Manual nested scrolling/clipping needs tracing (`help-rules.png`).
  - Inspect the remaining raw light-color treatment in `_rta.scss`; the
    EQ handles sit on an intentionally dark scrim and are not a defect.

## Decisions and measurements before implementation

These are not authorization to redesign the feature. Every one of them waits on
the user's answer and no agent may settle one on its own; they are parked on
feedback, and the work each gates cannot start before the answer.

- **Small panel text:** are the measured 11.52px chain-map/section labels too
  small? They were read as legible; this is not a demonstrated defect.
- **Lane ring memory:** measure combined capture/playback provisioning with many
  lanes before narrowing it. The old items quoted 256KB and 384KB for different
  paths, not a verified total. Capture selection must not disable playback of
  already recorded media; format changes must not find a missing ring.
- **Global note counter:** measure all-lane restatement before considering
  per-recording invalidation, which adds a lock-order edge.
- **Plugin-editor meter overhead:** two chain-end scans also run when only the
  plugin editor is watched. Measure before adding a second watch protocol.

## Reviews and external verification

- [ ] **Review the unpushed batch against `AGENTS.md`.** Read both individual
  commits and their aggregate diff; rank concrete failures separately from
  observations. A pass on 2026-09-07 covered `9ca24d44..275534ab` - the 26
  commits of that day, 36 files - across the ramp fix, the oversized-record
  change, the pitch/voice swap rewrite, `track_width`, `Block`'s
  `aria-disabled`, the e2e harness rework and `recording_references`. It found
  no functional defect and one ASCII violation, since fixed, and confirmed six
  of the seven areas by running something rather than by reading. What that
  pass did **not** reach is everything before `9ca24d44`: the last full
  adversarial pass reached `3be66b0b` (2026-09-06), before independent
  endpoints and recent reliability fixes.
  The later solo-safe review covered only that removal's engine/persistence.
  Outstanding areas include pitch/shift DSP correctness and listening,
  `sweep/src/colours.rs`, tools, network/peer/spectrum, track peaks/import/export,
  and Windows. The old literal `data-test` sweep was completed, not pending;
  passing source audits still does not establish runtime browser behavior.
- [ ] **Review the dark screenshots and remaining UI areas.** The last full
  visual pass reached `3be66b0b`; 169 dark frames were largely unread.
  Tracks/piano roll, plots/analyzers, manual and settings remain review gaps.
  Trace claims to current styles; use existing snapshots and do not add
  screenshot calls solely for review.

Batch adversarial and visual reviews recur when local work accumulates beyond
`origin/main`; completion of one pass does not retire that review practice.

## Parked

Each item below is blocked by something no agent in this checkout can supply.
The rationale is part of the item: unpark it when the stated blocker lifts, and
do not re-file it as ordinary work in the meantime.

- **Windows MIDI transport is missing.** Independent endpoints exist, but
  hardware MIDI and Virtual Instrument injection need a Windows event transport.
  *Parked on environment:* there is no Windows host reachable from here, and the
  user deferred win11 on 2026-09-06.
- **Compile and verify the Windows backend after the endpoint changes.** Linux
  checks do not cover WASAPI. Include `Control::rebind` feed/carries updates and
  `a_rebind_settles_what_an_output_strip_carries`. Use the worktree's
  `WIN_MOUNT` with `./win-build.sh -c` when Windows is available. *Parked on
  environment and on the user's 2026-09-06 deferral;* do not retry win11 for now.
- **Acknowledge note releases before retiring a remote-peer output.** The
  network send queue cannot prove remote consumption. PipeWire now retains the
  original MIDI endpoint for releases and downstream buffer acknowledgement,
  bounded by two seconds. Never pay old debt to a replacement port. *Parked on
  environment:* the PipeWire half is implemented with regressions and what
  remains is confirmation on a live daemon plus the Windows event transport
  above, which is itself parked.
- **Profile a metering browser desk before more frame optimization.** Establish
  analyzer cost and whether settings/plugin redraws matter beside meters;
  allocation counts alone are not a profile. *Parked on authorization:* this
  needs a built, instrumented desk under a profiler, and builds are user-run.
- **Verify the PipeWire report's proposed reproducer.** The source-checked draft
  is in `docs/pipewire-control-mixer-report.md`. It still needs an affected
  runtime version and an executable reproduction log; nothing has been submitted.
  *Parked on external dependency:* the affected upstream version is not installed
  here, and submitting the report upstream is the user's call, not an agent's.
- **Confirm a forced quantum still overrides per-node settings.** `clock.quantum`
  was 1024 with a 64/1024 range on the daemon checked 2026-09-07, and
  `clock.force-quantum` was 0 — nothing forced, and no node on the machine
  carried `node.force-quantum` or `node.latency` at all, so there was nothing for
  a forced quantum to override. *Parked on authorization:* proving the override
  means writing `clock.force-quantum` into the live daemon's metadata, which
  changes the quantum of the user's running audio interface. The driver-group
  half of the old item is answered and now in `AGENTS.md`.
- **Measure network MIDI on two machines for an hour.** Report clock drift and
  fast-path loss on a real network; repository checks cannot substitute. *Parked
  on environment:* only one machine is available to this checkout.
