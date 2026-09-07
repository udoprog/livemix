# TODO

Only unfinished work and unresolved decisions belong here. Project rules and
settled design decisions are in `AGENTS.md`; completed work is in Git history.
Prune an item when it lands or is rejected. Add tests with implementation,
especially real processing-cycle tests for audio/MIDI behavior.

Follow `AGENTS.md` for verification and coordination. Builds/tests remain
user-run by default; agents may compile
test targets with `cargo check` and must report that tests were not executed.
Exception for the current verification: the user explicitly requested a running
development version on 2026-09-07 and now explicitly requests an e2e regression.
Its necessary targeted builds and execution are authorized, not releases or
installation. The live browser check and both targeted keyboard e2e tests passed;
their implementation and verification details are in Git history and `AGENTS.md`.

## High priority: reported signal-path bugs

- [ ] **Enable generated audio on an unrouted MIDI-enabled channel.**
  **channel_surface:** adding a synthesizer or audio generator must make the
  channel carry audio when its configured audio width permits it, even without
  input-device routes. Check actual processing, carries, fader and audio meters;
  distinguish audio None from an unrouted mono/stereo channel.
- [ ] **Expose routable MIDI inputs on synthesizer plugins.**
  **channel_contract:** a synth's MIDI input must appear as a MIDI endpoint in
  plugin routing, analogous to audio effect inputs. Follow the endpoint through
  the contract, routing UI and actual delivery; do not offer a silent route.
- [ ] **Deliver MIDI track playback to a pre-fader channel tap.**
  **channel_backend:** reproduce the reported MIDI-enabled channel setup from a
  consistent copy of the production database. Never edit the original. Trace
  playback through the selected tap into the channel and synth, with processing
  regressions and browser coverage where practical.

Each item has its own agent and worktree. Finish or checkpoint the older work
below before switching branches; the lead reviews and merges ready changes.

Older batch paused at safe checkpoints (2026-09-07):

- **channel_contract:** bound e2e browser startup and teardown, including crashes.
- **channel_backend:** protect every live crossfade part during reaping and
  recording references held by active note undo.
- **channel_surface:** fix confirmed pitch/voice transition and tail defects;
  add high-sample-rate period-search coverage without choosing a Nyquist policy.
- **lead:** review and merge finished changes, maintain this list, and coordinate
  compile checks. No Windows work, installation or full test sweep in this batch.

## Routing, MIDI and DSP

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
- [ ] **Finish the pitch/voice source-review findings.** Fix low-note
  period-search coverage at 96/192 kHz.
  Do not choose the separate high-pitch policy.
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

- [ ] **Bound browser startup and cleanup in the e2e harness.** They run outside
  the per-test timeout. A Firefox graphics crash left WebDriver cleanup waiting
  indefinitely; cleanup must still reap the test's browser and driver on failure.
- [ ] **Protect every recording still needed by a take or active undo.**
  `snippet_files` and `orphaned_recordings` still read only the first crossfade
  part; reaping must preserve all live parts. Active note undo and saved placement
  steps must also protect the recordings their file work or restored parts need.

## UI fixes and investigations

- [ ] **Give strip context-menu buttons a shared layout.** Add a reusable CSS
  button-group pattern inside `<menu>`. Buttons should share the available width
  equally and have a sensible minimum size; wrap the group when necessary rather
  than squeezing buttons below that size. Apply it to the buttons at the top of
  strip context menus and check narrow menus as well as longer labels.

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
