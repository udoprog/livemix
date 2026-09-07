# TODO

Only unfinished work and unresolved decisions belong here. Project rules and
settled design decisions are in `AGENTS.md`; completed work is in Git history.
Prune an item when it lands or is rejected. Add tests with implementation,
especially real processing-cycle tests for audio/MIDI behavior.

Follow `AGENTS.md` for verification and coordination. Builds and tests remain
user-run by default. An agent may `cargo fmt` what it touched, `cargo check` the
affected test targets, and run the single named test it added; it must say so
and must not run a full sweep, e2e, a release or an installation without being
asked. The 2026-09-07 exception for a running development version and a
keyboard e2e regression is spent: both targeted keyboard e2e tests and the live
browser check passed, and their details are in Git history and `AGENTS.md`.

## High priority

- [ ] **Attribute the seven red unit tests and twelve red browser tests.**
  Measured either side of the 2026-09-07 landings: the workspace sweep was
  2251 passed / 8 failed before the synth-MIDI-input work settled
  `what_a_port_started_carrying_is_written_down_for_the_mixer`, leaving seven,
  and `cargo test -p e2e` was 388 passed / 13 failed, now twelve since
  `midi::a_bridged_keyboard_is_offered_by_its_own_name` was fixed. The seven are
  `an_expander_bus_keeps_the_scalar_threshold_when_gate_mode_ignores_its_knee`,
  `an_oversized_playback_record_does_not_block_later_notes`,
  `requests_during_either_half_of_a_pitch_swap_reach_the_requested_sound` and its
  voice twin, `every_persisted_type_survives_its_column`,
  `the_editor_split_is_stored_and_keeps_both_halves_reachable` and
  `every_styled_rule_is_written_or_accounted_for`. The two swap tests are *not*
  answered by the landed low-note period search, which only touched
  `history_len` and `shortest_peak`; they fail on mode changeover with "latest
  mode differs from the running frequency shifter". At twenty red the suite
  can no longer say whether a landing broke something without diffing two full
  runs, which is why these numbers are written here.

  Every one of the original eight is attributed, and seven to the commit
  that introduced the test itself, each of which is already on `main`:

  - `an_expander_bus_keeps_the_scalar_threshold_when_gate_mode_ignores_its_knee`
    came in with `8f47ad2c` *Share the expander gate knee with its optimized
    boundary*. Measured, by replacing the assertion with a print and running
    the sweep to the end rather than stopping at the first panic: **every**
    level above the -30 dB threshold is one ULP low, at both knees and on all
    64 samples of the block - -29.99 dB reads 1023520020 against its input's
    1023520021, and -24 dB reads 1031878741 against 1031878742. It is a
    uniform settled offset, not a knee or boundary artefact, and not a ramp
    still in flight. The test only ever showed -29.99 because it panicked
    there first.

    The desk around it is not the cause: rerunning the same rig with `range`
    set to 0, which puts the curve in `UnityRegion::All`, deviates on no
    sample at all. So the ULP enters the expander itself once it has a range
    to apply, somewhere between `PreparedCurve::gain` - which returns a
    literal `1.0` on the unity path and is separately pinned bit-exact by
    `expander_identity_boundary_tracks_the_effective_knee_with_its_guard` -
    and the sample the plugin writes. `Ramp::step` is the obvious suspect but
    reading it does not explain the result, because it snaps to the target
    inside `RAMP_SETTLED` (1e-7) and one ULP below 1.0 is 5.96e-8. Somebody
    should step through the gain the plugin actually applies rather than
    reason about it further; two readings of that code have now been wrong.

    Then decide the rule. A gate that rests a ULP below unity is inaudible,
    so the choice is whether "fully open" means bit-exact - if it does not,
    the assertion should say what it does mean instead of comparing bits.
  - `an_oversized_playback_record_does_not_block_later_notes` came in with
    `2194668f` *Retain MIDI release debt across bounded delivery buffers*.
  - Both swap tests came in with `8c55ea12` *Honor the latest pitch and voice
    request after an active transition*.
  - `what_a_port_started_carrying_is_written_down_for_the_mixer` came in with
    `bb82db14` and is now green: the assertion, not the behaviour, was wrong.
    A channel with no audio width gives its chain nothing to render into, so
    `midi_input()` plus a generator cannot carry audio; the fixture takes a
    mixed input, which is what it was always about.

  So these were not decayed tests: each arrived red with the work it was written
  for, and nothing since has touched them. Treat that as the finding - the gap
  is a landing that does not run a branch's own new test names, which cost two
  more repairs during this landing.

  The remaining two, `every_persisted_type_survives_its_column`
  and `the_editor_split_is_stored_and_keeps_both_halves_reachable`, are one bug
  and it is not livemix's: a `TracksConfig` written as `"editor-split":0.6`
  decodes as `0.6000000000000001`, and `0.35` as `0.35000000000000003`. The
  serialized text is right, so the loss is on the way in. Both values are
  exactly what `6.0 * 0.1` and `35.0 * 0.01` give in `f64`, while `6.0 / 10.0`
  and `35.0 / 100.0` give the literals back, so musli's JSON number parser is
  scaling by a power of ten instead of dividing by one and lands a ULP high.
  `musli` is a registry dependency at 0.1.5, not vendored here, so the fix is
  upstream and the user's call; nothing in this repo made these red. No branch
  carries a fix for any of them - checked against each branch's own base,
  not against `main`.

  What is left is deciding each one's fate, which is work rather than triage,
  and the browser failures, which are otherwise still unattributed. They are
  stable, and measured twice that way: a full run measured 387/14 and
  `--last-session` left thirteen; a later one measured 389/13 and
  `--last-session` left twelve. **Two browser tests fail only under build
  load** and pass when re-run alone -
  `tracks::a_lane_draws_a_take_of_each_kind` ("nothing has claimed the page
  yet") and `tracks::the_roll_stands_in_the_same_column_as_the_timeline`. Both
  surfaced while a worker was compiling on the same cores, so run the suite
  with nothing else building, and always re-run with `--last-session` before
  believing a new name. The twelve remaining are
  `buses::a_bus_of_notes_keeps_the_controls_it_cannot_use`,
  `dynamics::a_narrow_plugin_keeps_its_controls_inside_the_panel`,
  `faders::input_trim_fills_from_unity_without_changing_unipolar_settings`,
  `faders::short_strips_keep_a_usable_plugin_rail`,
  `faders::very_short_strips_scroll_to_optional_bottom_controls`,
  `mixer::a_fader_reads_out_its_position_and_its_peak`,
  `raw_settings::long_raw_keys_leave_room_to_read_and_edit_values`,
  `settings::solo_listening_settings_persist_without_retired_modes`,
  `settings::the_settings_pages_stand_open_when_there_is_room`,
  `tracks::a_lane_names_its_channel_in_the_channels_colour`,
  `tracks::lane_points_follow_audio_on_their_tap_and_playback_targets`,
  and `tracks::a_razor_cut_note_has_one_editable_onset_and_quantizes_once`.
  `shared::state::tracks::partial_and_failed_history_results_reach_the_log_reader`
  appears only under a parallel sweep and passes in isolation, so it is a
  load-sensitive flake rather than a regression.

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
- [ ] **Synth MIDI expression:** implement bend with an explicit bend range,
  aftertouch, sustain pedal, and optional MIDI-channel filtering. It is currently
  omni and reads note on/off plus CC 120/123.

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

- **High synth pitches:** keep aliasing, silence pitches above Nyquist, or clamp
  (which mistunes them)? The runaway oscillator magnitude is already fixed.
- **Quantize:** retain start-only snapping or also offer note-length snapping?
- **Drawing at a take's right edge:** keep silently shortening the new note,
  explain the clamp, or extend the take? It must not become an invisible note
  outside the requested part.
- **Short channel labels:** should M/L/R be localized? Full words already are.
- **Small panel text:** are the measured 11.52px chain-map/section labels too
  small? They were read as legible; this is not a demonstrated defect.
- **Unused `crates/locales`:** remove the generated crate or retain it as an
  artifact? No runtime crate depends on it, but tools still generate it.
- **Lane ring memory:** measure combined capture/playback provisioning with many
  lanes before narrowing it. The old items quoted 256KB and 384KB for different
  paths, not a verified total. Capture selection must not disable playback of
  already recorded media; format changes must not find a missing ring.
- **Global note counter:** measure all-lane restatement before considering
  per-recording invalidation, which adds a lock-order edge.
- **Plugin-editor meter overhead:** two chain-end scans also run when only the
  plugin editor is watched. Measure before adding a second watch protocol.
- **Noise polyphony:** independent white/pink voices grow louder when summed.
  Decide whether this is unwanted before changing the instrument's gain law.

## Reviews and external verification

- [ ] **Review the unpushed batch against `AGENTS.md`.** Read both individual
  commits and their aggregate diff; rank concrete failures separately from
  observations. The last full adversarial pass reached `3be66b0b`
  (2026-09-06), before independent endpoints and recent reliability fixes.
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
