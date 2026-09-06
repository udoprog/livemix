# TODO

Only unfinished work and unresolved decisions belong here. Project rules and
settled design decisions are in `AGENTS.md`; completed work is in Git history.
Prune an item when it lands or is rejected. Add tests with implementation,
especially real processing-cycle tests for audio/MIDI behavior.

Follow `AGENTS.md` for verification and coordination. Unassigned items remain
backlog. Current batches (each agent works in its own worktree):

- **channel_backend — priority 1:** implement the separate solo listening mix in
  the engine, API and control plane, with real processing-cycle regressions.
  Solo redesign will replace the old modes: use configured monitors, or the
  ordinary outputs when no monitor is configured, for the separate solo mix.
  Normal internal processing continues; other external audio stays quiet.
  MIDI keeps flowing normally during solo. Path-gating work is retired.
  The replacement path-gating draft is parked at `db0e05db`, not merged.
- **channel_contract — priority 2:** trace nested font-size containers in filters,
  plugin editors and menu hints; remove ineffective or accidentally compounded
  rules without changing the chosen text scale. Note undo remains drafted and
  awaits the partial-batch policy below.
- **channel_surface — priority 1:** update solo settings, explanations and browser
  regressions for the single listening-mix behavior; remove mode/dim controls.

Open product choices were sent to the user on 2026-09-06. Do not implement their
alternatives until answered. Builds/tests remain user-run; agents may compile
test targets with `cargo check` and must report that tests were not executed.
Partial undo policy is also awaiting the user's answer: retain successful parts
and keep failed parts retryable, or attempt rollback of the complete gesture.
The unmerged note-history draft is `codex/note-undo-integrity` / `743650ee`;
its partial-batch handling is not complete.

## Routing, MIDI and DSP

- [ ] **Replace path-gating solo with the requested separate solo mix.** Keep
  normal internal processing running, sum the selected signals for monitoring,
  and suppress normal external playback while solo is active. The user chose
  replacement of the old modes and ordinary outputs as the listening fallback
  when no monitor is configured. MIDI continues normally during solo.
  Cover shared buses, plugin-only
  feeds, tap-to-bus paths, recording, and MIDI-to-audio instruments with real
  processing-cycle tests. The older path-gating drafts are not the new design.
- [ ] **Windows MIDI transport is missing.** Independent endpoints exist, but
  hardware MIDI and Virtual Instrument injection need a Windows event transport.
- [ ] **Compile and verify the Windows backend after the endpoint changes.**
  Deferred at the user's request on 2026-09-06; do not retry win11 for now.
  Linux checks do not cover WASAPI. Include `Control::rebind` feed/carries
  updates and `a_rebind_settles_what_an_output_strip_carries`.
  Use the worktree's `WIN_MOUNT` with `./win-build.sh -c` when Windows is available.
- [ ] **Measure Voice Alien/Underwater tails.** Their feedback/all-pass histories
  remain outside the shifting presets' tail fix. Bound audible decay across
  sample rates and sweep positions before choosing a budget.
- [ ] **Finish the pitch/voice source-review findings.** Verify and fix lost mode
  changes during an active transition, Pitch's omitted pending harmonic tail,
  and low-note period-search coverage at 96/192 kHz. The existing Voice test
  currently expects the stale intermediate target. Add regressions rather than
  changing those expectations alone; do not choose the separate high-pitch policy.
- [ ] **Synth MIDI expression:** implement bend with an explicit bend range,
  aftertouch, sustain pedal, and optional MIDI-channel filtering. It is currently
  omni and reads note on/off plus CC 120/123.
- [ ] **Acknowledge note releases before retiring a remote-peer output.** The
  network send queue cannot prove remote consumption. PipeWire now retains the
  original MIDI endpoint for releases and downstream buffer acknowledgement,
  bounded by two seconds; verify this on a live daemon as well as the added
  regression tests. Windows needs an event transport first. Never pay old debt
  to a replacement port.

## Tracks, persistence and regression coverage

- [ ] **Test note-file failure during undo/redo.** The failure return/cursor
  restoration fix exists, but the store rig lacks deterministic failing I/O.
  Do not count successful undo tests as coverage of this path.
- [ ] **Build note undo inverses from actual file changes.** `apply_undo` still
  swaps the requested add/remove lists before file work, unlike the stated
  actual-result invariant. Also investigate failed apply versus concurrent
  `remember()` before changing cursor recovery; that residual race was not
  reproduced by the older review.

## UI fixes and investigations

Visual findings below retain their evidence, not a claim of fresh visual
verification. Existing screenshot sets are under
`/home/me/.claude/jobs/febefd45/tmp/`: `shots/`, `shots2/` (light), and
`shots-dark/`. Inspect the named frame and trace the current rule before editing.
The user's standard is modern, subtle, efficient and non-intrusive; use color
for meaningful signals. A narrow dock is a valid test case, not itself a bug.

- [ ] **Unify pre/post-fader strength and add a non-hue cue.** The strip,
  chain-drop and routing-matrix treatments use different alpha/wash strengths;
  red/green alone distinguishes signal flow. Keep the matrix's existing
  connected/off/impossible glyph distinctions.
- [ ] **Clarify nested font-size containers.** `$text-base` resolves differently
  inside `.filter-bar`, `.plugin-editor` and `menu-item`;
  `.matrix-filter-name` is a no-op and `menu-hint` compounds `$text-row`.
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
