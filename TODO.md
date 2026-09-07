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

## High priority: reported signal-path bugs

- [ ] **Expose routable MIDI inputs on synthesizer plugins.**
  **channel_contract, dispatched 2026-09-07 on `codex/synth-midi-inputs`:** a
  synth's MIDI input must appear as a MIDI endpoint in plugin routing, analogous
  to audio effect inputs. Follow the endpoint through the contract, routing UI
  and actual delivery; do not offer a silent route. `codex/virtual-routing-visibility`,
  `codex/notes-only-plugin-picker` and `codex/dormant-midi-rule-label` hold
  neighbouring attempts worth reading before editing.
- [ ] **Deliver MIDI track playback to a pre-fader channel tap.**
  **channel_backend, dispatched 2026-09-07 on `codex/midi-track-playback-tap`.
  Re-scoped 2026-09-07:**
  the delivery half has landed - `Processor::read_inputs` now hands a port's own
  MIDI endpoint to its chain, so a synth on the channel sounds from whatever
  reaches that endpoint. What remains is getting track playback onto it through
  the *selected* tap: reproduce the reported MIDI-enabled channel setup from a
  consistent copy of the production database at `~/.config/livemix/livemix.db`,
  which is present. Never edit the original. Trace playback through the selected
  tap into the channel and synth, with processing regressions and browser
  coverage where practical.

## Checkpoints awaiting lead merge

Reviewed 2026-09-07. Each branch is one clean commit in its worktree with
nothing uncommitted, and each satisfies a numbered item below rather than
standing on its own. None has been verified by the lead yet, so a merge still
needs the targeted tests and the incremental browser suite the landing calls for.

- `codex/protect-recording-references` @ ebc6b4a3 in `channel-backend`, one
  commit over `state/tracks.rs`. Adds `recording_references`, widens
  `snippet_files` and `orphaned_recordings` past the first crossfade part, and
  carries three async regressions for reaping, placed parts across history and an
  evicted note claim. Satisfies *Protect every recording still needed by a take
  or active undo*.
- `codex/e2e-browser-deadlines` @ c30e266d in `channel-contract`, one commit over
  `crates/e2e`. Bounds session creation, quit and reaping in `driver.rs`, adds
  `worker_with`, and carries twelve harness regressions for timeouts, protocol
  errors, hung quits, crashes and cancellation. Satisfies *Bound browser startup
  and cleanup in the e2e harness*.
- `codex/pitch-voice-transition-fixes` @ ec6a9493 in `channel-surface`, one
  commit over `plugins/pitch.rs` and `plugins/shift.rs`. Scales the decimated and
  full-rate search histories with the rate via `history_len`, adds
  `shortest_peak`, and covers 70/110 Hz at 48/96/192 kHz. Satisfies the
  low-note half of *Finish the pitch/voice source-review findings* and chooses no
  Nyquist policy.

The stale `keyboard-investigation` worktree and branch were pruned on 2026-09-07;
its head was already an ancestor of `main`.

## Routing, MIDI and DSP

- [ ] **Measure Voice Alien/Underwater tails.** Their feedback/all-pass histories
  remain outside the shifting presets' tail fix. Bound audible decay across
  sample rates and sweep positions before choosing a budget. The numeric decay
  is measurable here; the audible half needs the user.
- [ ] **Finish the pitch/voice source-review findings.** The low-note
  period-search coverage at 96/192 kHz sits on `codex/pitch-voice-transition-fixes`
  above and is unmerged. Do not choose the separate high-pitch policy.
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
- [ ] **Name a second MIDI bridge in the device list.** A running daemon
  published `bluez_midi.server` beside `Midi-Bridge`, both `Midi/Bridge`.
  `web::components::midi_devices::offers` handles it correctly as one device, but
  the prose and the fixtures assumed a single bridge node, so check the list, the
  written rule and `probe.rs` against two of them.

## Tracks, persistence and regression coverage

- [ ] **Bound browser startup and cleanup in the e2e harness.** They run outside
  the per-test timeout. A Firefox graphics crash left WebDriver cleanup waiting
  indefinitely; cleanup must still reap the test's browser and driver on failure.
  Implemented on `codex/e2e-browser-deadlines` above and unmerged.
- [ ] **Protect every recording still needed by a take or active undo.**
  `snippet_files` and `orphaned_recordings` still read only the first crossfade
  part; reaping must preserve all live parts. Active note undo and saved placement
  steps must also protect the recordings their file work or restored parts need.
  Implemented on `codex/protect-recording-references` above and unmerged.

## UI fixes and investigations

- [ ] **Give strip context-menu buttons a shared layout.** Add a reusable CSS
  button-group pattern inside `<menu>`. Buttons should share the available width
  equally and have a sensible minimum size; wrap the group when necessary rather
  than squeezing buttons below that size. Apply it to the buttons at the top of
  strip context menus and check narrow menus as well as longer labels. This is
  the next dispatch when a worker slot frees.

Visual findings below retain their evidence, not a claim of fresh visual
verification. The screenshot sets were confirmed present on 2026-09-07 under
`/home/me/.claude/jobs/febefd45/tmp/`: `shots/` (108 frames), `shots2/` (168,
light) and `shots-dark/` (169). Inspect the named frame and trace the current
rule before editing. The user's standard is modern, subtle, efficient and
non-intrusive; use color for meaningful signals. A narrow dock is a valid test
case, not itself a bug.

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
