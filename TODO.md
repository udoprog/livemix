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
crash in the build itself. The runner now holds a project-wide OS file lock
through preparation, browser execution and cleanup, shared by Git worktrees.
This serializes cooperating e2e runners; it does not gate independent Cargo or
Trunk commands, or old runner binaries without the lock.

Still not an agent's to start without being asked: a full workspace sweep, an
unfiltered `cargo test -p e2e`, a release build, or an installation. The
2026-09-07 exception for a running development version and a keyboard e2e
regression is spent: both targeted keyboard e2e tests and the live browser check
passed, and their details are in Git history and `AGENTS.md`.

## High priority

Historical verification, not a result for the current HEAD: on 2026-09-07 the
workspace sweep went from 2251 passed / 8 failed to **2271 passed / 2 failed**,
and `cargo test -p e2e` from 388 / 13
to **402 passed / 0 failed**. The last two were one upstream defect and are
green as of musli 0.1.6; the sweep has not been re-run since, so 2273 is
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

- [ ] **Verify the interrupted session's final landings on main.** The
  2026-09-07 wind-down found all eight remaining worktrees clean, including
  their indexes and untracked files. Their implementation changes are already
  on main; the surviving side heads are ancestors, identical patches, or older
  versions superseded on main. No implementation needs merging again.
  Source/history reconciliation is not fresh runtime verification. In
  particular, `05349379` explicitly says its lane-points browser test was not
  run. Run the targeted regressions for `88b3b6dc` (Drag/Paint), `84cbf435`
  (NumberField Enter and mapping persistence), `b34ee6ee` (MIDI take edges),
  `72fc8549` (independent quantize choices), `9ab23165` (shortened-note notice),
  `05349379` (configured lane points), and `fdaf7a6d` (MIDI-bus fixture and
  processing cycle). The corresponding implementation tasks are closed; this
  item tracks their integration evidence, not permission to redo them.

  The bus checks include
  `what_a_bus_started_carrying_is_written_down_for_the_mixer`,
  `a_cycle_leaves_a_bus_of_notes_saying_a_microphone_reaches_it`, and
  `a_pass_visits_a_bus_only_where_something_of_its_kind_reaches_it`.
  Run browser checks together at a quiet point with `E2E_DIST` unset, then
  `--last-session` for failures. No full sweep or application build was run
  during the wind-down. The new project-lock subprocess regression was run
  separately and passed; it does not establish these browser behaviors.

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
- [ ] **Clarify whether bus MIDI support gates delivery or presentation.**
  The 2026-09-07 user decision already settles the bands and control greying:
  they follow configured audio width and MIDI support. Do not reopen that
  decision because older `AGENTS.md` sections describe `MidiMeter::Auto`.
  The remaining distinction is that `refresh_feeds` can publish bus events
  while MIDI support is off, whereas `strip.rs::watchable` follows configured
  support. The review measured a MIDI-fed mono bus publishing
  `{audio: false, events: true}` while its configured answer was
  `{audio: true, events: false}`. Confirm the intended delivery/watch behavior
  with the user before changing the engine.

  The fixture defect is separate and fixed in `fdaf7a6d`: `midi_bus()` now
  uses `Kind::None`, and the mixer seeds from the bus's published carries.
  `4dd4abee` had already corrected the audio-pass assertion for a bus without
  audio width. Do not restore the superseded claim that this repair is still
  blocked on deciding the meter model.
- [ ] **`raw.rs` cannot write the bus row it now shows.** `MidiEnabled` joined
  `ConfigField::BUS_ROW`, so `crates/livemix/src/raw.rs` lists a `midi-enabled`
  row for every bus while `crates/web/src/components/raw.rs`'s `bus` has no arm
  for it and silently returns false. Ports have had the same gap all along, so
  it is not new - only newly reachable. Found by the 2026-09-07 review.
- [ ] **One synth test now passes vacuously.**
  `synth.rs::a_voice_above_the_sample_rate_stays_bounded` measures a flat zero,
  because the strike it fires is refused before it reaches the pool. The bound
  it asserts holds without proving anything. The author documented that honestly
  in its doc comment rather than leaving it quiet; decide whether it wants a
  reachable pitch or retiring.
- [ ] **Saw and square alias more than the triangle now does.** Measured at note
  108 with `worst_fold` in `mixer/tests.rs` on 2026-09-07: saw and square read
  -31.9 dB at 44.1k and -30.2 dB at 48k, against the corrected triangle's
  -48.8 dB - and against the *naive* triangle's -33.8 dB. So the two waveforms
  that have a correction are now the two worst, and the one that had none is the
  cleanest. Partly fair, since their partials fall as 1/k where a triangle's
  fall as 1/k squared, so there is more up there to fold. Whether the two-point
  polyBLEP is worth extending is unmeasured, and extending it touches both
  waveforms at once.

  The leads found beside the Nyquist work are still open and still undiagnosed:
  the generator plugin is bounded out of the same exposure by `ParamDesc::hz`
  capping `freq` at 20000 against a wanted rate of 48000, and `pitch.rs` can
  shift a high input above Nyquist - a shifter's aliasing story is resampled
  input rather than a generated waveform, so it is a different question.
- [ ] **The Traffic window displays no traffic at all.** User-reported
  2026-09-07, and it is not confined to one source: nothing appears for the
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
- [ ] **Reconcile stale model explanations in `AGENTS.md`.** The sections
  "What a strip offers follows what reaches it", "A meter preference is not a
  capability", and "A bus is not a signal kind" still describe removed
  `MidiMeter`, `signal`, or transient-carries presentation. The 2026-09-07
  configured-channel decisions supersede those descriptions. Preserve the
  reasons for separate audio/MIDI processing and tail demand while updating
  the obsolete model claims; do not turn them into new feature decisions.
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
