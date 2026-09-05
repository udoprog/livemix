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

### Tracks

**The piano roll landed 2026-09-05** (`015e7349`, `f45a3d93`, `9bee4e1f`,
`1ab182e4`, `289fca49`): notes read and written, zoom and pan on both axes,
selection, move, resize, delete and velocity, all on the existing undo history.
What is left is what it stopped short of, and each of these is small.

- [ ] **A note cannot be drawn onto a take.** Every other gesture landed;
  creation did not. `api::EditNotes` already carries it — an `add` with an empty
  `remove` — so this is a gesture and a message rather than a layer.
  **Recommended: a double-click on empty roll**, because every other gesture
  there is modeless and a third tool beside Hand and Cut would make creation the
  one that needs a mode.

- [ ] **Note edits ignore the snap setting that take moves honour.** There is
  already a user-facing snap toggle and a `snap_point(want, Landing::…)`; a note
  edit should go through it with a `Landing` of its own rather than inventing a
  modifier. Two ways of placing a thing in time on one screen, one of which
  quietly does not snap, is the kind of difference nobody reads as deliberate.

- [ ] **Nothing on screen says the roll has gestures.** `alt` is the pitch axis
  — `alt`+wheel zooms it, `alt`+`shift`+wheel pans it, `alt`+drag sweeps a
  selection — and a hand that never holds `alt` never finds any of it. *Fit the
  notes* only appears in the lane menu once a lane has been zoomed.
  **Recommended: the lane menu carries them**, since it exists, costs no screen
  space, and is already where *Fit the notes* lives.

### Surface

- [ ] **`side_name` means two different things, and one of them has three
  spellings.** Found reading the session's own work back 2026-09-05, and most of
  it is mine.

  `plugins.rs`'s `side_name(channel, width)` answers `M`/`L`/`R` — *which side
  of a stereo pair a channel is*. `routing.rs`'s `side_name(side: Direction)`
  answers `input`/`output` — *which side of a plugin a port is*. Same name, two
  unrelated questions, and a reader who has met one meets the other expecting it.

  Then the first question has two more answers in the same file as the second:
  `routing.rs`'s `side_of(channel)` is `L`/`R` with no mono case, and
  `Effect::side` is `L`/`R` falling back to the effect's *name*. Three spellings
  of one idea, disagreeing about what a mono channel is called.

  One function, named for the question rather than the word — `channel_side`
  beside `port_side` — and the mono case decided once.

- [ ] **`.toolbar-glyph` and `.toolbar-press` differ by two properties.** Both
  size an `<inline-toggle>` to the toolbar's 1.1em row and undo the square; the
  press one also keeps a gap because it carries a word beside its glyph. Written
  as two classes on two days by the same hand. A modifier on one would say the
  relationship the pair currently only implies.

## New tasks

**The intake.** Provided as written - by the user, or by an investigation
running alongside - and the lead vets each one and files it under a group above,
or opens a group for it. An entry sits here only until it has been read.

- **The browser died mid-suite once, and two tests were blamed for it.** Seen
  2026-09-05 on the fourth full run of the day, the three before it green on the
  same code. `mixer::a_dcas_connect_view_pins_itself_and_reaches_outputs_and_buses`
  failed with *invalid session id — tried to run command without establishing a
  connection*, and `mixer::a_strips_menu_opens_its_own_rules` hit `--timeout`.
  Both passed on `--last-session` in under five seconds.

  So it is Firefox or geckodriver going away, not the desk — but the suite
  reports it as two test failures, which is the shape that wastes an afternoon
  next time. Worth a session that can tell *the browser went away* from *the test
  was wrong*, since the runner already reads the driver's output and could say so.
  Recorded rather than chased: one sighting, no reproduction.

## Standing tasks

**Neither of these is pruned when it is done, because being done is temporary.**
Everything else on this list is finished once and struck off; each of these runs
again the next time the condition under it is true, so they carry no checkbox -
a box that can never stay ticked says the wrong thing about the item under it.
Both were established 2026-09-05, the day the first of each was run.

**The condition for both is the same**: `main` has moved and `origin/main` has
not. Nothing here is ever pushed, so `origin/main` is a fixed marker that moves
only when the user pushes - which makes `git log --oneline origin/main..main`
exactly *what has landed that nobody outside this machine has seen*. Run each
against that range, and **against a batch rather than against every commit**: 31
had piled up before the first pass, and a pass per commit would have found less
while costing more. The judgement of *enough* is the lead's, and a run of work
that touched one area is the unit worth reading, not a count.

**Last run** - the one thing on these items that has to be updated each pass,
because it is what makes the range computable next time:

| review | last run against |
|---|---|
| adversarial | `ba9cdead`, 2026-09-05 |
| visual | `ba9cdead`, 2026-09-05 |

### An adversarial review of what has landed and not been pushed

One agent, in a worktree of its own, **read-only**: it reports and does not fix,
so that what it finds is triaged here rather than folded into `main` by whoever
happened to find it. It reads commit by commit as well as in aggregate, because
a defect a later commit hid is invisible in the final diff.

What it reads against is `AGENTS.md` - the realtime rules, the panic ban, the
lock order that holds today and is guarded by nothing, the comment that no
longer describes its code, the test that would still pass with the feature
removed, the seam left half wired. **Findings come back ranked, each with a
failure scenario**: file, function, the state that produces it, and the wrong
answer it gives. Anything without a failure scenario is an observation and is
reported as one - a review that cannot say what breaks is a style pass wearing a
severity column.

It is told what this file already parks, so a known and deliberate decision is
not re-reported as a finding every pass.

### A visual review of the surface as it renders

One agent, in a worktree of its own, **read-only**. It harvests screenshots from
the snapshots the e2e tests already take -
`E2E_SHOTS=<absolute dir> cargo test -p e2e -- <filter>`, an absolute directory
so the images do not land in the checkout - and **does not add snapshot calls to
make more**, because what the suite already photographs is the surface the suite
already covers. It then puts the images in front of `fable` subagents for design
feedback, and **verifies every claim against the stylesheet before it becomes a
finding**: a screenshot tells you something looks wrong, never why, and a
subagent describing one can be confidently wrong about the cause.

**The standard is the user's, given 2026-09-05, and is not the reviewer's to
revise**: *a modern and subtle look and feel; a work space that is simple and
efficient and non-intrusive.* In practice - saturated colour kept for things
that are actually signals, contrast spent where meaning lives and nowhere else,
density that suits a long session at a desk, and one idea drawn one way in both
of the places it appears. Two greys three percent apart are a defect rather than
a nuance.

Findings name the token or the rule that produces them, and separate what was
traced from what was only seen. **The harness's own ~320px docked window is not
a defect** and is the first thing to rule out on anything that looks cramped.

## Open decisions - the user's, not a worker's

None of these is work. Each is a question that has to be answered before the
work under it means anything.

Three came out of landing MIDI tracks on 2026-09-05, and each is a question
about what a MIDI lane's surface should *offer* rather than about how anything
works. None of them blocks the piano roll.

- **A MIDI lane's tap point is decorative.** Nothing stands between two points of
  a MIDI strip — trim, polarity, balance and the fader are all arithmetic on
  samples — so `capture_events` and `play_events` ignore the `Insertion` and
  serve every lane on the target. Both say so in their own doc comments, but the
  surface still offers a tap-point picker on a MIDI lane. **Hide it there, or
  leave a setting that means nothing?**

- **A MIDI lane's fader means nothing** for the same reason; only its mute and
  its solo act. Scaling velocity would be the way to make it mean something, but
  that changes what was played rather than how loudly it is heard, so it was not
  done. **Leave the fader inert, scale velocity, or take the fader off a MIDI
  lane?**

- **A MIDI lane still provisions its audio rings**, about 384 KB apiece and never
  written. Harmless, and it keeps `Formats` uniform so flipping a lane's signal
  cannot find a ring missing. **Worth the memory for the uniformity, or should a
  MIDI lane provision only what it uses?** The lead's answer is *keep them*: the
  same trade as `arrangement_of`'s counter below, and 384 KB against a signal
  flip finding a ring missing is not close.

- **A note edit restates every lane**, because `arrangement_of` takes one global
  note counter. Narrowing it to the recording would put `recordings` under
  `tracks` in the documented lock order. **The lead's answer is to leave it**, and
  it is recorded here rather than acted on: the lock order holds today and is
  guarded by nothing, so adding an edge to it buys an optimisation nobody has
  measured with a deadlock nobody would find. Revisit only with a measurement.

## Operational - the user's to settle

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
