# TODO

Only unfinished work and unresolved decisions belong here. Project rules and
settled design decisions are in `AGENTS.md`; completed work is in Git history.
Prune an item when it lands or is rejected. Add tests with implementation,
especially real processing-cycle tests for audio/MIDI behavior.

Follow `AGENTS.md` for verification and coordination. Unassigned items remain
backlog. Current batches (each agent works in its own worktree):

- **channel_backend — priority 1:** explicit MIDI panic delivery under output
  backpressure. Solo redesign is waiting for clarification: the user now wants a
  separate bus summing soloed signals, with normal internal processing retained
  and normal external playback suppressed. Path-gating implementation is paused;
  confirm mode replacement, monitor fallback and external MIDI behavior first.
  The replacement path-gating draft is parked at `db0e05db`, not merged.
- **channel_contract — priority 1:** note undo based on actual changes and
  deterministic failure coverage; then atomic disk-lane claim and migration
  guard regressions. Report each completed item separately.
- **channel_surface — priority 2:** bipolar trim fill and keyboard access to
  typed fader values.
  Use separate commits and browser regressions for behavior changes.

Open product choices were sent to the user on 2026-09-06. Do not implement their
alternatives until answered. Builds/tests remain user-run; agents may compile
test targets with `cargo check` and must report that tests were not executed.
Partial undo policy is also awaiting the user's answer: retain successful parts
and keep failed parts retryable, or attempt rollback of the complete gesture.

## Routing, MIDI and DSP

- [ ] **In-place output solo must open its feeding paths**, for audio and MIDI,
  while unrelated paths remain subject to solo. Preserve a single processing
  graph: do not create private versions of a shared bus per destination.
  Parked draft `codex/output-solo` / `b275ddab` is not merged and predates
  solo-safe removal; rework before reuse.
- [ ] **Include plugin-output taps in output solo.** Add reverse reachability
  and destination gating for `Taps::deliver` / `deliver_bus`, including
  tap-only output feeds and tap-to-bus paths. Require real audio-cycle coverage.
- [ ] **Windows MIDI transport is missing.** Independent endpoints exist, but
  hardware MIDI and Virtual Instrument injection need a Windows event transport.
- [ ] **Compile and verify the Windows backend after the endpoint changes.**
  Linux checks do not cover WASAPI. Include `Control::rebind` feed/carries
  updates and `a_rebind_settles_what_an_output_strip_carries`.
  Use the worktree's `WIN_MOUNT` with `./win-build.sh -c` when Windows is available.
- [ ] **Measure Voice Alien/Underwater tails.** Their feedback/all-pass histories
  remain outside the shifting presets' tail fix. Bound audible decay across
  sample rates and sweep positions before choosing a budget.
- [ ] **Synth MIDI expression:** implement bend with an explicit bend range,
  aftertouch, sustain pedal, and optional MIDI-channel filtering. It is currently
  omni and reads note on/off plus CC 120/123.
- [ ] **Filter the plugin picker for notes-only buses.** Most offered effects
  cannot act until a synth precedes them.
- [ ] **Release notes before deleting their output transport.** Ordinary pending
  release retry is fixed, but removal currently destroys the output before
  another cycle can deliver its offs. This needs bridge lifetime/ordering work
  on both platforms; never pay the debt to a replacement port.
- [ ] **Explicit MIDI panic can still lose messages to backpressure.**
  `panic_into` pushes 64 messages once and ignores rejection; the trigger is
  consumed even if an output is full. Ordinary route-release retries do not
  cover this separate path. Require a partly full output regression.
- [ ] **Make explicit MIDI panic reach internal synths.** The current panic
  sends controllers to external MIDI outputs and clears trackers, but does not
  inject those messages into bus synths. Keep this separate from output retry.
- [ ] **Refresh carries after output format negotiation.**
  `Processor::set_format(Input, ...)` refreshes feeds; the output branch waits
  for a later settle. Windows rebind covers only one caller.
- [ ] **Separate watched-bus MIDI traffic from port traffic.** `note_bus_midi`
  shares the bounded monitor ring using `PortId::EMPTY`; a busy bus evicts port
  lines, and port-source retirement cannot address that bus identity.
- [ ] **Prove progress for an oversized disk-playback frame group.**
  `play_events` relies on its capacity pre-check before `EventProducer::write`.
  Check a group larger than the ring; distinguish this from the now-fixed
  oversized record in the mixer's playback accumulator.
- [ ] **Remove the stale expander fast-path boundary formula.**
  `PreparedCurve::new` still adds half the knee in gate mode. It is conservative,
  not incorrect output, but duplicates a rule now resolved elsewhere.
- [ ] **Remove the unused `Playback::playing` field.** It is assigned but not read.

## Tracks, persistence and regression coverage

- [ ] **Simplify `MixConfig::shown` and `by_default`.** Strips no longer default
  to hidden. Remove the unused half of the stored visibility model coherently.
- [ ] **Make single-MIDI-take export refuse explicitly.** `export::take` currently
  fails through audio `file::open` rather than checking the take's kind.
- [ ] **Show both media kinds in mixed-lane metadata.** Rate/Channels/Samples in
  the lane menu describe only audio.
- [ ] **Add browser coverage for the capture picker on a bus lane.** The existing
  picker fixture uses an input port; engine coverage is not this UI assertion.
- [ ] **Preview take dragging in the piano pane.** The list moves the take's
  preview while the pane keeps drawing its stored position.
- [ ] **Test note-file failure during undo/redo.** The failure return/cursor
  restoration fix exists, but the store rig lacks deterministic failing I/O.
  Do not count successful undo tests as coverage of this path.
- [ ] **Build note undo inverses from actual file changes.** `apply_undo` still
  swaps the requested add/remove lists before file work, unlike the stated
  actual-result invariant. Also investigate failed apply versus concurrent
  `remember()` before changing cursor recovery; that residual race was not
  reproduced by the older review.
- [ ] **Test atomic disk-lane claims against reprovisioning.** `claim_disk`
  already returns formats and ends under one guard; the concurrency regression
  for the old two-lock window is still missing.
- [ ] **Strengthen migration rerun coverage.** The retired
  `the_migration_does_not_run_twice` test no longer exists. Check that its
  replacement, `migrations_are_recorded_and_idempotent`, detects removing the
  applied-migration guard, not merely that an idempotent script stays harmless.

## UI fixes and investigations

Visual findings below retain their evidence, not a claim of fresh visual
verification. Existing screenshot sets are under
`/home/me/.claude/jobs/febefd45/tmp/`: `shots/`, `shots2/` (light), and
`shots-dark/`. Inspect the named frame and trace the current rule before editing.
The user's standard is modern, subtle, efficient and non-intrusive; use color
for meaningful signals. A narrow dock is a valid test case, not itself a bug.

- [ ] **Anchor raw bipolar range fill at zero.** Config Input trim uses
  `input.form-range-input` and appears half filled at unity, unlike its rotary.
  Do not change the unipolar `settings::db_range` behavior.
- [ ] **Unify pre/post-fader strength and add a non-hue cue.** The strip,
  chain-drop and routing-matrix treatments use different alpha/wash strengths;
  red/green alone distinguishes signal flow. Keep the matrix's existing
  connected/off/impossible glyph distinctions.
- [ ] **Give the plugin rail a minimum height and let short strips scroll.**
  See `fader-short.png` at 700px. Retain the empty alignment rail on strip
  kinds that cannot host plugins; do not repeat the reverted fader-flex change.
  Check optional rows and mute/readout alignment across strip kinds.
- [ ] **Clarify nested font-size containers.** `$text-base` resolves differently
  inside `.filter-bar`, `.plugin-editor` and `menu-item`;
  `.matrix-filter-name` is a no-op and `menu-hint` compounds `$text-row`.
- [ ] **Keep MIDI-learning visible throughout its animation and reconcile
  attention timing.** `control-learning` fades fully transparent; recording,
  learning and toolbar-solo cues use inconsistent timing/stepping.
- [ ] **Finish three styling consolidations:** move deliberately fixed
  `$meter-under/warn/over` colors into the theme table without changing them;
  stop the settings dropdown wearing the draggable-tab `.tab` class; give
  `.dsp-legend-swatch` and `.rta-swatch` one em-based sizing rule, leaving
  entity `.swatch` separate.
- [ ] **Bound long-name columns.** The raw data table's auto key column starves
  values (`raw-page.png`); a one-strip group's `.group-title` truncates
  “Buses” despite adjacent space.
- [ ] **Close the class-audit prose loophole.** `mentioned()` treats any quoted
  word as a class use; tooltip “click to cycle” keeps unwritten `.cycle` alive.
  Check `.midi-filter` and `.card` too. Require class context, not a token
  appearing in arbitrary user-facing text.
- [ ] **Replace the idle MIDI readout on MIDI-only DCAs.** Such a DCA renders
  `MidiReadout`, but its `SampleSource::None` can only report idle.
- [ ] **Keep a narrow DCA assignment row on one line where it fits.**
  `EntityTable` stacks a short token and unlink icon; a scoped opt-out needs
  a class prop.
- [ ] **Draw the DCA's chosen color in its lists.** `.dca-token` uses fixed
  `$dca-color` while callers supply an inert `--port-color`.
- [ ] **Provide keyboard access to the fader's typed value.** Enter/Space on
  `PressReadout` snap to unity; only the pointer context menu opens the field.
- [ ] **Fix horizontal scrolling in a 320px plugin panel.** This subsumes the
  duplicate clipped expander `∞:1` reports; inspect `expander-gate.png` and
  `expander-ratio.png`.
- [ ] **Trace remaining visual observations before treating them as defects:**

  - Resting/default magenta toggles may dominate the desk; inspect `lit()`
    and pressed buttons. The alleged different “All” toggle color was disproved.
  - Off-state `block-variant` pastels may read as active in light theme.
  - Piano-roll key coloring may differ from the virtual keyboard; unverified.
  - Invalid plugin-value field may lack its intended danger ring/bubble.
  - Remove icons and drop-target boundaries may express one action differently.
  - Window titles may wrap beyond fixed title height (`transfer-meters.png`).
  - “Minilab3: MCL” may clip without ellipsis (`routing-output-feeds.png`).
  - Settings backgrounds may use indistinguishable nearby colors.
  - Manual nested scrolling/clipping needs tracing (`help-rules.png`).
  - Inspect the remaining raw light-color treatment in `_rta.scss`; the
    EQ handles sit on an intentionally dark scrim and are not a defect.

## Documentation and tooling

- [ ] **Write help for the on-screen control surface.** The concepts parenthesis
  and hardware MIDI page do not explain it.
- [ ] **Finish controller/surface/mixer vocabulary cleanup.** Inspect
  `e2e/tests/e2e/mixer.rs`, web `mix.rs` / `mix_view.rs` / `strip.rs`,
  and server audio control, mixer tests/capture and shared control. A renamed
  e2e test also needs its registration changed.
- [ ] **Fix misleading/orphaned docs:**

  - `quantize_button` claims grid-off is unreachable despite `grid_menu.rs`.
  - `mixer/capture.rs` links nonexistent `Captures::is_empty`.
  - `routing.rs`: paragraphs above `Effect`, `head_icon` and `filters`.
  - PipeWire `Bridge::update_from_client`: unrelated recording/plugin docs.
  - Explain why `Port::absent_channel_label` cannot use the port's width to
    choose M/L/R; blindly sharing `channel_label` would mislabel missing channels.
- [ ] **Check locale-country flag generation against the actual locale set.**
  The generated set follows `iso639/data/to-3166.csv`; an unmapped country gets
  the UN fallback. Avoid introducing a heavy `api` dependency into the
  Trunk pre-build tool merely to fix a flag.

## Decisions and measurements before implementation

These are not authorization to redesign the feature.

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
- [ ] **Profile a metering browser desk before more frame optimization.**
  Establish analyzer cost and whether settings/plugin redraws matter beside
  meters; allocation counts alone are not a profile.
- [ ] **Verify the PipeWire report's proposed reproducer.** The source-checked
  draft is in `docs/pipewire-control-mixer-report.md`. It still needs an affected
  runtime version and executable reproduction log; nothing has been submitted.
- [ ] **Verify MIDI driver-group/quantum behavior on a running system.**
  Controller links are separate from audio, but check the actual Midi-Bridge
  group and whether `clock.force-quantum=64` still overrides per-node settings.
- [ ] **Measure network MIDI on two machines for an hour.** Report clock drift
  and fast-path loss on a real network; repository checks cannot substitute.

Batch adversarial and visual reviews recur when local work accumulates beyond
`origin/main`; completion of one pass does not retire that review practice.
