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

### Surface

- [ ] **Two `clickable` spans are left of §5.7's audit**, checked 2026-09-05:
  `toolbar.rs`'s windows button (`toolbar-windows`) and `strip.rs`'s gain
  readout (`position`). A span with `class="clickable"`, `role="button"` and a
  hand-rolled `onkeydown={press()}` is `Toggle`/`InlineToggle` written out
  longhand. The rest of the sweep landed as `eda57872`; this is the tail, and it
  is recorded nowhere but `UI_COMPONENTS.md` §5's header note.

### Voice

- [ ] **A voice changer: one plugin, a preset per voice.** Asked for by the user
  2026-09-05, with `~/repo/AndroidMic/RustApp/src/audio/postprocessing.rs` named
  as a source of worked implementations. **One `PluginKind::Voice`, not one kind
  per voice** — the ask is *toggle between voices*, and a `Unit::Choice`
  parameter is how this desk already spells a toggle between characters
  (`generator::WAVEFORMS`). The chain rail then shows one slot whose character
  changes, rather than seven slots of which six are bypassed.

  **The voices**, each a preset over the same machinery rather than its own code
  path. Ratios are the reference's, which are worth keeping because somebody
  tuned them by ear:

  | voice | what it is | reference |
  |---|---|---|
  | Chipmunk | pitch × 1.5 | `post_apply_pitch_shift(.., 1.5, 1.0)` |
  | Giant | pitch × 0.75 | `post_apply_pitch_shift(.., 0.75, 1.0)` |
  | Demon | pitch × 0.8 blended under the dry at 0.65 — the beating is the growl | `post_apply_pitch_shift(.., 0.8, 0.65)` |
  | Robot | ring/vocoder against a fixed carrier | `post_apply_vocoder(.., 4, 120.0, 2.8, 0.9)` |
  | Radio | bandpass about 1.2 kHz, Q 1.5, driven into clip | `post_apply_walkie_talkie(.., 1200.0, 1.5, 5.0, 1.0)` |
  | Underwater | phaser, 1.5 Hz over 150–1200 Hz | `post_apply_phaser(.., 1.5, 150.0, 1200.0, 0.6, 0.7)` |
  | Alien | flanger — a modulated short delay with feedback | `post_apply_flanger` |

  **The reference's `Robot` preset is marked as not sounding great by its own
  author**, in a comment. Take the structure, not the verdict: a 4-band vocoder
  driven by a 120 Hz sawtooth is a thin robot, and either more bands or a plain
  ring modulator is likely to sound better. Try both and keep the one that does.

  - [ ] `api::PluginKind::Voice` — variant, `ALL`, `short`, `label`, `tag`.
  - [ ] `dsp::descriptor` — a `VOICE` descriptor and a `pub mod voice` of
        parameter indices, `AUDIO_ONLY` in and `MAIN_ONLY` out. Parameters:
        `voice` (`ParamDesc::choice`), `amount` (percent, what the voice's own
        character control is bound to), `mix` (percent), `output.gain` (dB).
  - [ ] `crates/livemix/src/plugins/voice.rs` — the processor.
  - [ ] `plugins::instantiate` and `mod voice`.
  - [ ] The editor: an arm in `Plugins::editor` that hides the parameters a
        voice does not use, the way the generator's arm hides `FREQ` on a noise
        waveform. `amount` means a different thing per voice, so its label comes
        from the voice rather than from the key.
  - [ ] `en-US.ftl`: the plugin's name, the parameter labels, the voice names.
  - [ ] An e2e that adds a Voice, switches the voice, and reads the switch back
        after a reload.

  **Building blocks, and what is already here.** Filtering is
  `dsp::biquad` — `Coeffs::band`, `low_pass`, `high_pass`, and `Biquad::process`
  — and nothing new is needed for Radio or the vocoder's band split. What is
  *not* here:

  - **A pitch shifter.** `plugins::delay_line::Delay` is an integer delay that
    crossfades when it is retargeted; a shifter needs a fractional read at a
    phase that moves every sample. Port the reference's: a ring buffer, two taps
    a half-window apart, linear interpolation, triangle envelopes crossfading
    between them. Cheap, and the artefacts are the well-known ones.
  - **An LFO and an all-pass chain** for Underwater, and a **modulated
    fractional delay** for Alien. Both are small and neither has a home yet.

  **The realtime constraint that will bite.** `Plugin::reconfigure` runs on the
  audio thread (`Slot::advance` calls it), so the shifter's ring buffer and the
  flanger's delay must be sized **once**, for the longest window at
  `delay_line::MAX_RATE`, and never resized when a voice or a rate changes — the
  window then moves *within* a buffer that is already long enough. `reverb.rs`
  does exactly this and has a test saying so
  (`delay_memory_is_provisioned_once_and_reused_across_varying_block_lengths`);
  write the equivalent one here.

  **Switching a voice must not click.** Every voice is a different signal path,
  so the switch is a crossfade rather than a splice. `GainSmoother` is what the
  chain already uses to fade a slot in and out; the cheapest honest answer is to
  fade the wet path down, swap, and fade it back up. Decide this before writing
  the processor, not after.

## New tasks

**The intake.** Provided as written - by the user, or by an investigation
running alongside - and the lead vets each one and files it under a group above,
or opens a group for it. An entry sits here only until it has been read.

- **Two text fields are controlled the way the analyzer's range was**, found
  while fixing it. Yew retypes an `<input>` from its props on every render its
  component makes, so a controlled field is safe only where every keystroke is
  fed straight back into the value it is given. `NumberField` now holds what is
  typed itself; `TextInput` still does not, and two of its callers take only
  `onchange` - the tracks directory (`Settings::tracks_page`) and a template's
  name (`Settings::strip_templates_page`). Neither window repaints on its own
  today, so neither is a live bug - which is exactly what the range was until an
  analyzer was put in a window that repaints. Either give `TextInput` the same
  held state or have both callers feed `oninput`.

- **Nothing stops the next `rgba($some-color, 0.5)`**, and one of those does
  nothing at all rather than failing. Every `$*-color` but `$light-color`,
  `$dark-color` and the plot colours is `var(--the-same-name)`, so Sass writes
  `rgba(var(--primary-color), 0.35)` straight through; the browser parses it,
  substitutes, finds the legacy `rgba()` cannot take a hex, and falls back to
  the property's initial value. A background goes transparent and a dotted
  border disappears, with nothing said anywhere. Fifteen of them were found and
  moved onto `theme.alpha()` on 2026-09-04, `::selection` among them - which is
  why a selection could be made and not seen. `tools check-classes` already
  reads the stylesheets, and a check that no `rgba(`/`rgb(` is handed one of
  those variables is a few lines in a place that already exists.

- **The three generated stylesheets disagree with their own generator**, and it
  takes two facts to see it. `generate::svg_names_scss` writes
  `// @generated by cargo run -p tools; do not edit by hand.` as its first
  line; `_flags_generated.scss`, `_icons_generated.scss` and
  `_taps_generated.scss` all begin at `$names: (` with no such line. So any run
  that actually writes rewrites all three with a header nobody committed. The
  reason that stays invisible is the second fact: `generate_scss` opens with a
  `stale()` mtime gate against `3rdparty/flag-icons`, `3rdparty/heroicons` and
  the taps directory, and returns early when the outputs are newer — which they
  are in any settled checkout, so the command is a no-op and looks clean. It
  writes when something makes the outputs stale: a fresh worktree, a submodule
  init, a rebase that touches `3rdparty/`. One line ends it either way — commit
  the three files with their headers, or drop the header from
  `svg_names_scss`.

  **This entry was pruned once on a bad reading and put back.** A `tools scss`
  run that printed nothing was taken as proof the header claim was fiction; it
  was the `stale()` gate declining to write. A generator that no-ops is not a
  generator that agrees with its output — check what it *would* write, by
  reading it or by touching an input, before calling such an entry stale.

## Open decisions - the user's, not a worker's

None of these is work. Each is a question that has to be answered before the
work under it means anything.

**Empty as of 2026-09-03.** What was answered is in `AGENTS.md`.

## Operational - the user's to settle

- **`worktree-agent-a4dfc04f635dbc427` is finished, unmerged and now overtaken**,
  as of 2026-09-05. It sits at `bb1c8a04` — "The chain is a set of a plugin's
  outputs, and they are summed" — and reworks a plugin's in-chain setting from
  one exclusive output into a per-output set that is summed, splits the plugin
  editor's foot into inputs and outputs sections each with its own press into
  the routing matrix, and fixes `tools check-classes`, which computed a
  dead-rule list and then printed the other one.

  Main has since grown the same feature from the user's own instruction, and a
  wider one: `api::ChainPorts` is a mask **per side**, so inputs carry the
  switch too, every input a plugin declares is keyable (`api::PluginKey`
  replacing the one sidechain column a plugin used to have) and stands on the
  routing window's destination axis, and the in-chain switch is on every line an
  effect puts on either axis. See the plugin-ports section of `AGENTS.md`.

  **Nothing in it is left to salvage**: the check-classes fix, which was the one
  reason to read the branch before dropping it, landed on main in `3cf9d0f0`.
  So this is a plain delete whenever the user wants it, and the only worktree
  left — the other thirteen were pruned 2026-09-05, every one of them landed or
  superseded:

      rm -rf .claude/worktrees/agent-a4dfc04f635dbc427
      git worktree prune
      git branch -D worktree-agent-a4dfc04f635dbc427

- **Two of the user's own branches want deleting**, decided 2026-09-03. Neither
  is merged and neither is wanted: `worktree-cut-tool` is the earlier draft of
  the razor that landed on 30 August as `c9c8e5ed`, and `worktree-routing-tweaks`
  is two commits at 2 ahead and 207 behind, which is a rewrite rather than a
  merge. The commands are the user's to run:

      git branch -D worktree-cut-tool
      git branch -D worktree-routing-tweaks

  Both stay recoverable through the reflog. Their tips are recorded here so they
  can be found afterwards without one: `worktree-routing-tweaks` carries *Say
  what a line carries, and reach a rule from the line it holds* and *Stand a
  turned line's press at the foot of its band*.

  **The lesson from mapping the conflicts, which was wasted effort**:
  `git diff main...branch` (three dots) shows what happened *on the branch since
  it diverged*, so the razor read as something the branch **added**. Both sides
  had it. `git diff main..branch` (two dots) would have shown that at once.
  **Three-dot answers "what happened here", not "what would this bring".**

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

  **DECIDED 2026-08-31: report it upstream, and do not bound the suite.** The
  workaround would hide the fault. **The report is drafted at
  `~/projects/repos/musli/musli-web-bug.md`** and is the user's to send.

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
- **Report the PipeWire control-mixer defect upstream.** Drafted at
  `~/projects/repos/musli/pipewire-control-mixer-bug.md`. In one line:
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
