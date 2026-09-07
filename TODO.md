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

- [ ] **Clear the last three red unit tests and the twelve red browser tests.**
  The workspace sweep is 2266 passed / 4 failed, and `cargo test -p e2e` is
  390 passed / 12 failed. It was 2251 / 8 and 388 / 13 at the start of
  2026-09-07; the mixer, expander, oversized-record and pitch/voice swap
  failures were all fixed that day, along with one browser test.

  **The finding worth keeping from that triage:** every one of the original
  eight arrived red with the very commit that introduced the test - `8f47ad2c`,
  `2194668f`, `8c55ea12`, `bb82db14` - and nothing since had touched them.
  They were not decayed tests. Two of the three checkpoint branches landed the
  same day also shipped their own new tests failing. The gap is a landing step
  that never runs a branch's new test names; `git log -S "<test name>" -- <path>`
  attributes one in a second, so this is cheap to check and cheap to prevent.

  Of the four the sweep still reports, one is not a failure:
  `shared::state::tracks::partial_and_failed_history_results_reach_the_log_reader`
  appears only under a parallel sweep and passes in isolation.

  The three real ones:

  - `every_persisted_type_survives_its_column` and
    `the_editor_split_is_stored_and_keeps_both_halves_reachable` are one bug and
    it is not livemix's. A `TracksConfig` written as `"editor-split":0.6`
    decodes as `0.6000000000000001`, and `0.35` as `0.35000000000000003`. The
    serialized text is right, so the loss is on the way in, and both values are
    exactly what `6.0 * 0.1` and `35.0 * 0.01` give in `f64` while `6.0 / 10.0`
    and `35.0 / 100.0` give the literals back - musli's JSON number parser is
    scaling by a power of ten instead of dividing by one. `musli` is a registry
    dependency at 0.1.5, not vendored here, so the fix is upstream and the
    user's call.
  - `every_styled_rule_is_written_or_accounted_for` lists 16 rules nothing
    writes, most of them `block.*` in `_controls.scss`. Each needs a writer, an
    allowance entry with a reason, or deleting.

  The twelve browser failures are dispatched on `codex/red-browser-tests`. Some
  real failure text, to save re-running:
  `tracks::a_lane_names_its_channel_in_the_channels_colour` says "Records and
  Plays are not one run";
  `tracks::lane_points_follow_audio_on_their_tap_and_playback_targets` times out
  waiting for `lane-menu-point` to match 2 nodes;
  `tracks::a_razor_cut_note_has_one_editable_onset_and_quantizes_once` says "the
  continuation became a second physical note".

  **Two browser tests fail only under build load** and pass when re-run alone -
  `tracks::a_lane_draws_a_take_of_each_kind` ("nothing has claimed the page
  yet") and `tracks::the_roll_stands_in_the_same_column_as_the_timeline`. Both
  surfaced while a worker was compiling on the same cores. Run the suite with
  nothing else building, and always re-run with `--last-session` before
  believing a new name; that is what distinguished them both times.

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
- [ ] **Reconcile a port's `carries` after a track is retargeted onto it.**
  `Tracks::point_has_audio` reads `port.carries.audio`, and after a track's tap
  is moved onto a freshly added MIDI-only port that still reports audio, so the
  tap point is never disabled. `Carries::configured` computes the right answer
  when the port is created; whatever later reconciles `carries` against the
  desk's actual routing - `SharedState::set_port_carries` - does not keep it
  once the retarget happens. Found 2026-09-07 while fixing the browser suite;
  it is the remaining half of
  `tracks::lane_points_follow_audio_on_their_tap_and_playback_targets`, whose
  two test-level bugs are already fixed, so that test is a live reproducer.
- [ ] **Keep a razor-cut note one note across its parts when quantized.**
  `Tracks::quantize` in `editor.rs` is scoped per `(snippet_id, part)`, so it
  moves only the owning part's copy of a razor-cut note. The continuation in
  the next part then loses its "same physical note" identity and reads back as
  an independent note - five notes become six. Fixing it means making quantize,
  or the continuation's own reconciliation, follow the owning note's onset
  across parts, which is a model change rather than a local fix. Reproducer:
  `tracks::a_razor_cut_note_has_one_editable_onset_and_quantizes_once`.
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
