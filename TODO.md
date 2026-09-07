# TODO

Only unfinished work and unresolved decisions belong here. Project rules and
settled decisions are in `AGENTS.md`; completed work is in Git history.
Prune an item when it lands or is rejected. Add tests with implementation,
especially real processing-cycle tests for audio/MIDI behavior.

Follow `AGENTS.md` for verification. Agents may format touched files, check
affected test targets, run newly added named tests, and run their own filtered
e2e tests with the harness's frontend build. Leave `E2E_DIST` unset when testing
frontend changes. The project-wide runner lock serializes e2e runs across
worktrees, but independent Cargo/Trunk commands and old binaries bypass it.
A full workspace sweep, unfiltered browser suite, release build, installation
or live application run still needs explicit authorization.

## Verification still outstanding

- [ ] **Verify the final NumberField and MIDI-bus changes.** The saved mapping
  result predates `84cbf435`; verify Enter commits, blur still commits, and
  `midi::a_mapping_is_told_what_to_listen_for` checks the persisted mapping.
  For `fdaf7a6d`, run
  `what_a_bus_started_carrying_is_written_down_for_the_mixer`,
  `a_cycle_leaves_a_bus_of_notes_saying_a_microphone_reaches_it`, and
  `a_pass_visits_a_bus_only_where_something_of_its_kind_reaches_it`.
  Check the new cycle expectation against `refresh_feeds` masking audio on a
  bus with no audio width; the fixture now uses `Kind::None`.

  The broader interrupted-session verification item is narrowed: saved runs
  `20260907-140628-soft-note-70d9`, `20260907-140955-brisk-bus-f8ce` and
  `20260907-141348-clear-dial-c26d` record passing roll-editing and lane-point
  regressions after their landings. Do not repeat them solely because their
  original commit messages said they had not yet run.
- [ ] **Investigate the parallel history-log test flake if it recurs.**
  `shared::state::tracks::partial_and_failed_history_results_reach_the_log_reader`
  previously failed in a parallel sweep and passed alone. The e2e runner lock
  does not serialize unit tests. Record the competing work and failure before
  changing the test; an isolated pass does not explain the race.

## Routing, MIDI and DSP

- [ ] **Measure Voice Alien/Underwater tails.** The shifting presets already
  have tail accounting; Alien/Underwater feedback and all-pass histories do not
  have a measured budget. Bound decay across sample rates and sweep positions
  before choosing one. Numeric decay can be measured in tests; the audible
  threshold needs the user.
- [ ] **Measure idle port-chain cost before adding a tail gate.**
  `Processor::read_inputs` keeps an audio-width port active when its chain
  produces audio, including an idle synth with MIDI support. Buses already
  have `BusData::tail`; ports have no equivalent. Distinguish continuously
  sounding generators from silent synths before deciding what can sleep.
  Include pitch/voice Hilbert-pair processing: both paths now stay warm on
  every sample to avoid re-entry transients, so an optimization must preserve
  that behavior and cannot simply stop feeding the unselected path.
- [ ] **Cover a mode swap redirected to a third mode.** _(dispatched: synth-dsp worker)_ Existing pitch/voice
  tests cover requests during both halves of a swap and returning to the
  original sound. Add the distinct mid-fall case `TWELVE_TET` toward
  `FREQUENCY`, then `HERTZ`, and the applicable voice equivalent. Verify the
  final sound and transition continuity; hand-tracing the shared harmonic
  engine does not establish either.
- [ ] **Synth MIDI expression:** add bend with an explicit bend range,
  aftertouch, sustain, and optional MIDI-channel filtering. The current synth
  is omni and handles note on/off and CC 120/123.
- [ ] **Clarify whether bus MIDI support gates delivery or presentation.**
  Bands and control greying already follow configured audio width and MIDI
  support, per the 2026-09-07 user decision. The remaining distinction is that
  `refresh_feeds` propagates bus events even with MIDI support off, while
  `strip.rs::watchable` follows configured support. Confirm the intended
  delivery/watch behavior with the user before changing the engine. Do not
  reopen the settled meter presentation or conflate this with the repaired
  MIDI-bus fixture.
- [ ] **Make raw MIDI-support rows writable for both ports and buses.**
  The server exposes `MidiEnabled` in their raw settings, but
  `crates/web/src/components/raw.rs` has no dispatch arm in either `port`
  or `bus` and returns false. Use the existing MIDI-support mutators and
  verify saving and reloading both rows.
- [ ] **Replace or retire the synth's obsolete phase-bound regression.** _(dispatched: synth-dsp worker)_
  `synth::a_voice_above_the_sample_rate_stays_bounded` still asserts a loose
  amplitude bound, but Nyquist rejection now refuses its strike and it measures
  zero. Decide whether it should assert rejection explicitly or exercise a
  reachable oscillator case; it no longer tests phase wrapping as described.
- [ ] **Measure whether saw/square need stronger anti-aliasing.** Triangle
  now uses polyBLAMP. At note 108, the earlier measurements put saw/square
  worst folds at -31.9 dB (44.1k) and -30.2 dB (48k), versus triangle's
  -48.8 dB at 44.1k. Saw/square have stronger upper partials, so that comparison
  alone is not a defect; measure the benefit and cost before extending their
  two-point polyBLEP.
  Separate leads remain unmeasured: the generator's 20 kHz descriptor limit
  was checked against a wanted 48 kHz rate, and pitch shifting can move input
  above Nyquist. Resampled-input aliasing needs a different investigation from
  oscillator correction.
- [ ] **Reproduce the remaining Traffic silence on the affected desk.**
  The live-arrival browser test
  `midi::a_message_sent_while_the_window_is_up_arrives_in_it` passes, but
  injects at `on_midi_message`, downstream of transport and ears. Backend
  coverage also exists: controller processing-cycle tests call
  `deliver_controllers`, and the ignored native probe
  `a_message_sent_to_midi_through_reaches_the_ear` exercises PipeWire and ALSA.
  Reuse these rather than treating the delivery path as wholly untested.

  For the reported physical-device failure, establish the window's
  "Listening to" list and `Logging` setting first. No controller/watch means
  no ear; stored `midi-log = 0` disables logging. If both are correct, trace
  `reconcile_ears`, `drain_ears` and `deliver_controllers`, including joining
  a controller after startup. These are hypotheses, not established causes.
  The virtual-instrument meter probe already covers injection and scheduling,
  but does not establish Traffic publication; check that separately once the
  physical path has a baseline. Live reproduction remains with the user or an
  explicitly authorized run.

## UI fixes and investigations

- [ ] **Keep piano-roll note labels legible at useful zoom levels.** _(dispatched: piano-keys worker)_
  User-reported: the note names on the keys become unreadable when the keys
  are narrow, and their colors are too muted. Hide labels when zooming out
  leaves insufficient room rather than clipping or crowding them, and restore
  them when they fit. Improve label contrast in both themes, consistent with
  the shared piano-key color treatment below. Verify the visibility threshold
  while zooming and resizing the editor.
- [ ] **Align piano-roll row shading with the keyboard's black keys.** _(dispatched: piano-keys worker)_
  User-reported: the darker pitch rows appear to correspond to white keys
  rather than black keys, as though the shading is inverted. Check the pitch
  mapping and row alignment before changing colors. Dark-key rows should align
  with the matching black keys across octaves, zoom levels, and vertical pans;
  cover this correspondence with a regression test.
- [ ] **Brighten the virtual piano keys and share colors with the piano roll.** _(dispatched: piano-keys worker)_
  User-reported: the virtual keyboard's keys look unnecessarily muted. Increase
  their brightness and use the same key colors in the virtual piano view and
  the piano-roll editor. Reuse shared CSS or color tokens so the two views stay
  consistent. Check light and dark themes, keeping white/black keys and pressed
  states clearly distinguishable.
- [ ] **Make track-header resizing reliable alongside track reordering.** _(dispatched: track-header worker)_
  User-reported: dragging to resize the track head is unreliable and appears
  to trigger or compete with dragging to reorder tracks. Reproduce the gesture
  conflict and check resize-handle hit testing, event propagation, and pointer
  ownership before choosing a fix. A drag starting on the resize handle must
  resize without reordering; dragging the reorder area must still reorder
  normally. Add browser coverage for both gestures and cancellation.
- [ ] **Make the piano-roll header reflect what is being edited.** The
  `.tracks-editor-head` section currently provides little useful information.
  When the editor focuses on one MIDI take, use it to show information about
  that take. When the editor shows the whole track, use it for the track's
  controls. Reuse the existing take information and track-control components
  and styling where practical, and keep the header synchronized when the
  editing scope or the underlying take/track changes.
- [ ] **Audition pitches immediately from the piano-roll editor.** Pressing
  a pitch in the editor should immediately send the matching MIDI note-on to
  the playback feed of the track that owns the edited MIDI take. Use that
  track's current playback destination, so the user hears the instrument the
  take will actually play through. Send note-off when the press is released,
  and release outstanding audition notes on cancellation, editor closure, or
  a playback-feed change; a changed destination must not strand a note on the
  previous one. Preserve the existing note-entry behavior while adding audible
  feedback. Test pitch and destination through a real processing cycle, plus
  release and cancellation behavior.
- [ ] **Show a selection marquee in the piano roll.** User-reported: dragging
  a selection shows no selection box. Draw a visible rectangle while selecting
  notes so the drag's extent is clear, and keep it aligned during zoom and pan.
  Match the Tracks editor's selection styling and verify that the marquee
  disappears when the gesture completes or is cancelled.
- [ ] **Soften the MIDI-take background in the piano roll.** User-reported:
  the background within a MIDI take is too intrusive. Use a less saturated
  color that keeps the take's extent identifiable without competing with notes,
  the selection marquee, or the playhead. Check light and dark themes and keep
  the treatment consistent with the Tracks editor.
- [ ] **Let Quantize choose a time interval or a musical subdivision.**
  Reuse the grid settings interface and terminology for two timing modes:
  **Time** uses a fixed interval in seconds or milliseconds; **Tempo** uses
  beats per minute (BPM) and a **note value**. When the grid is tempo-based,
  make the quantization note value selectable: whole notes, half notes,
  quarter notes (1/4), eighth notes (1/8), sixteenth notes (1/16), and finer
  supported divisions. Offer **Straight** and **Triplet** subdivisions, with
  musician-facing labels such as "1/8 note" and "1/8-note triplet". A triplet
  interval is two-thirds of the corresponding straight note value: three
  eighth-note triplets occupy one quarter-note beat. Keep the timing controls'
  layout and styling consistent with grid configuration, and make clear which
  interval Quantize will apply rather than requiring the user to infer it from
  the visible grid. Preserve the existing independent **Starts** and **Lengths**
  choices. Test clock-time intervals, BPM conversion, straight and triplet
  values, and length quantization that never deletes a short note.
- [ ] **Give the piano roll the requested scroll controls and timeline.**
  User-requested: ordinary vertical scrolling zooms the piano roll (scrolling
  out zooms out); horizontal scrolling pans along time; Ctrl + vertical scroll
  pans up/down through note pitches. Update the existing wheel handling and
  help text to match, and test that each gesture changes only its intended
  axis or zoom without also scrolling the surrounding window.
  Show an interactive timeline/ruler inside the piano-roll editor, with the
  same playhead positioning and dragging behavior as the Tracks timeline.
  Keep it aligned with the notes while zooming and panning. Reuse the Tracks
  timeline's components and CSS where practical so ticks, labels, playhead,
  sizing, and interaction states remain consistent, including at narrow widths.
- [ ] **Make the piano-roll toolbar look and feel like the Tracks toolbar.**
  User-reported: Tracks shows text on its Drag/Paint buttons, while the roll
  shows icons alone; the roll's navigation buttons also use a different style
  and size. Compare `tracks/editor.rs::editor_bar` and its tool picker with
  `tracks/transport.rs`. Give the roll matching visible tool labels and align
  button heights, padding, icon sizes, spacing, and interaction states through
  shared components and CSS classes rather than separate lookalike rules.
  Keep the two tool selections independent; this is presentation consistency,
  not a change to what the tools operate on. Verify both bars together at normal
  and narrow widths, including navigation controls and active/disabled states.
- [ ] **Finish Rotary's disabled and keyboard behavior.** `Block` is fixed;
  the component sweep found `Toggle`, `InlineToggle`, `MenuItem` and
  `Switch` already expose disabled state. `Rotary` still gates drag/set/reset
  messages but renders only `unavailable`, without `aria-disabled`, keyboard
  handling or tabindex. Decide its interaction as a whole and test the rendered
  semantics. Display-only readouts and meters are outside this task.
- [ ] **Unify pre/post-fader strength and add a non-hue cue.** Strip,
  chain-drop and matrix rules still use different washes. Preserve the
  matrix's connected/off/impossible glyph distinctions.
- [ ] **Trace remaining visual observations against current styles.**
  Existing evidence is under `/home/me/.claude/jobs/febefd45/tmp/`:
  `shots/` (108 frames), `shots2/` (168 light frames) and `shots-dark/`
  (169 frames). A narrow dock is valid; it is not itself a defect.
  The desired treatment is modern, subtle, efficient and non-intrusive, with
  color carrying meaning.

  - Resting magenta toggles may dominate the desk; inspect `lit()` and pressed
    states.
  - Off-state `block-variant` pastels may read as active in light theme.
  - Compare remove icons and drop-target boundaries for equivalent actions.
  - Check title wrapping against fixed title height (`transfer-meters.png`).
  - Check clipping/ellipsis for "Minilab3: MCL" (`routing-output-feeds.png`).
  - Check whether settings backgrounds remain distinguishable.
  - Recheck manual scrolling/clipping (`help-rules.png`) after the manual
    reorganization in `d0e8ee11`; the old observation is not proof of a
    current defect.
  - Inspect remaining light-color treatment in `_rta.scss`; the EQ handles'
    intentionally dark scrim is outside this concern.

## Measurements awaiting the user's go-ahead

These remain parked on feedback. Measure before proposing a redesign; the
measurement is not permission to change the model.

- **Lane ring memory:** measure combined capture/playback provisioning with
  many lanes. The old 256KB/384KB figures describe different paths, not a
  verified total. Capture selection must not disable playback, and format
  changes must not find a missing ring.
- **Global note revision:** `restate_lanes` still rebuilds every lane after a
  note edit. Measure its cost before considering per-recording invalidation,
  which adds a lock-order dependency.
- **Plugin-editor meter overhead:** measure the two chain-end scans while only
  the plugin editor is watched before adding another watch protocol.

## Remaining reviews

- [ ] **Review the unpushed work outside the completed passes.** The last full
  adversarial review reached `3be66b0b`. A later pass covered
  `9ca24d44..275534ab`; the solo-safe pass covered that removal's engine and
  persistence. The worktree wind-down reconciled branch contents, not the
  correctness of every intervening change. Remaining areas include independent
  endpoints/reliability changes, pitch/shift DSP and listening,
  `sweep/src/colours.rs`, tools, network/peer/spectrum, track peaks and
  import/export, and Windows. Review individual commits and aggregate behavior;
  completed source audits do not establish browser or audio behavior.
- [ ] **Update stale model explanations in `AGENTS.md`.** "What a strip
  offers follows what reaches it", "A meter preference is not a capability",
  and "A bus is not a signal kind" still describe removed `MidiMeter`,
  `signal`, or transient-carries presentation. Align them with the configured
  channel model while preserving reasons for separate processing passes and
  tail demand.
- [ ] **Finish the visual review.** The last full pass reached `3be66b0b`;
  dark frames, tracks/piano roll, plots/analyzers, manual and settings remain
  gaps. Use the existing screenshots and current styles; do not add screenshot
  calls solely for review. Consolidate findings with the UI list above.

## Parked on environment or authorization

- **Windows MIDI transport and backend verification.** Independent endpoints
  exist, but hardware MIDI and virtual-instrument injection still lack a
  Windows event transport. WASAPI changes also need compilation and tests,
  including `Control::rebind` and
  `a_rebind_settles_what_an_output_strip_carries`. No Windows host is
  available, and the user's 2026-09-06 win11 deferral still applies. When it
  lifts, point `./win-build.sh -c` at the checkout actually under test.
- **Remote-output note-release acknowledgement.** Network queue admission
  still cannot prove remote consumption. PipeWire already retains the original
  endpoint until releases and downstream buffers drain, with a two-second
  bound; live-daemon confirmation remains. Keep remote acknowledgement
  separate from this implemented native guarantee, and never transfer release
  debt to a replacement endpoint. Windows transport remains blocked above.
- **Profile a metering browser desk before more frame optimization.**
  Measure analyzers and settings/plugin redraws beside meters. Allocation
  counts do not replace profiling. A built, instrumented live desk still
  needs explicit authorization.
- **Verify the PipeWire report's reproducer.**
  `docs/pipewire-control-mixer-report.md` is a source-checked draft, not an
  executed reproduction or submitted report. The affected upstream version
  is unavailable here; obtain an executable reproduction log when it is.
  Submission remains the user's call.
- **Confirm forced quantum overrides per-node settings.** The previous daemon
  check had `clock.force-quantum = 0` and no per-node force/latency properties,
  so it did not exercise an override. Proving it changes the running audio
  interface's metadata and needs explicit authorization. The driver-group
  question is already settled in `AGENTS.md`.
- **Measure network MIDI between two machines for an hour.** Clock drift and
  fast-path loss need a real network; only one machine is available.
