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

**The thirteen that stood here landed 2026-09-03.** The
group that held most of them was compatibility weight, and what governs that is
in `AGENTS.md`'s *Workflow* rather than here, since it outlives any list.

### The form toggle is `<toggle>`, and the audit of every `<button>` says where it is not

Filed 2026-09-03 from a full audit of every `<button>` in `crates/web/src`,
judged against `AGENTS.md`'s rule that a press which says whether something is
on is `components::Toggle`. The precedent landed as `a66e7d31` (the showing
bar's All press). The browser e2e selectors are attribute-only
(`[data-test='…']`, never `button[data-test=…]`), so swapping the element breaks
nothing — what breaks is anything `Toggle` does not carry, which is what the
first item is for.

- [x] **Give `Toggle` the passthroughs the conversions need.** It forwards only
  `data-test` and `data-output`. The audit found sites carrying `data-control`
  (`plugins.rs:964`, `routing.rs:2252` — and `data-control` is load-bearing in
  `surface.rs`'s e2e), `style` and `oncontextmenu`
  (`midi_monitor.rs:606/1001`), `data-unreachable` (`routing.rs:2661`),
  `aria-disabled` where `disabled` is conditional (`routing.rs:2567`), and
  `data-controller` (`midi_monitor.rs:1005`, named by no e2e selector, so the
  decision is whether it is worth carrying at all). One passthrough decision
  covers them all.
- [x] **`controllers.rs`** — `controller-feedback` (824, `SetFeedback(id, !…)`),
  `controller-share` (839), `controller-listen` (927), `controller-drive`
  (940, has `disabled`). All inside `div.segmented`; no snags.
- [x] **`settings.rs`** — `peers-udp` (1415, `SetDatagrams(!udp_on)`) and
  `server-satellite` (1872, `SetSatellite(!on)`). No snags.
- [x] **`rules.rs`** — `rule-enabled` (479, `SetEnabled(link, !on)`); the one
  toggle in the audit carrying **no `aria-pressed` at all**, which the
  conversion fixes for free.
- [ ] **`rta.rs`** — `rta-source-filter` (1466, toggles hidden) is converted;
  `rta-view-*` (1408) is not. The views are `Msg::ToggleReading`, a
  multi-toggle that must keep one reading on and disables the last one —
  toggle-shaped, but the constraint wants a decision before converting.
- [x] **`midi_monitor.rs`** — `midi-source-only` (606) and `midi-device`
  (1001), both toggling `Msg::Only`.
- [x] **`routing.rs`** — `matrix-open` (2567, `ToggleOpen`),
  `routing-power` (2252), `routing-in-chain` (2263), and the two
  `matrix-filter` runs (2661 kinds, 2695 signals) — the same family as the one
  already converted in `mix.rs`; the house's own words for those are *two
  toggles, not a closed choice*.
- [x] **`plugins.rs`** — `plugin-gate` (964, `SetParam(… Bool(!on))`).
- [ ] **The spans that say whether something is on.** `window/render.rs:801`
  `surface-edit` and `:825` `mix-edit` (both flip `!editing`) and
  `toolbar.rs:1054` `toolbar-dsp` are converted. The same titlebar row holds
  three the audit missed: `window-float` (`render.rs:405`, flips floating and
  says it only through its icon), `window-maximize` (`render.rs:411`,
  `active` when maximized, no `aria-pressed`), and `config-remove`
  (`render.rs:775`, `active` while the removal is armed) — same wrongness on
  clickable `<span>`s.
- [ ] **`ControllerName` is a name that is sometimes a press, and its press is
  sometimes a toggle.** `midi_monitor.rs:737` passes it `active={only}` and
  `Msg::Only((!only).then_some(…))` (`midi-devices-only`), and it draws that as
  a raw `<button>` wearing an optional `aria-pressed` (`controllers.rs:1088`).
  The name that happens to be pressed wants the same treatment as the presses
  above.
- [ ] **Decide the closed choices.** `control_menu.rs:383` `control-widget`,
  `settings.rs:846` tabs, `help.rs:264` page rail, `dsp.rs:1290` span chips,
  `settings.rs:1513` jitter depths and `tracks/transport.rs:180`'s tool picker
  press nothing off — they are one-of-N choices wearing `aria-pressed` (the
  tools wearing `components::Toggle` itself). `MenuItem` already takes
  `pressed` and is the house row for a menu (`control-widget`); the tabs, the
  rail and the chips want the house pattern named before anything is moved.
- [ ] **Decide the reverse: `Toggle` under a press that is an action, not a
  state.** `logs.rs:382` `logs-folder` opens the folder and `midi_monitor.rs`'s
  `midi-monitor-all` (:412) and `midi-monitor-clear` (:422) reset or clear,
  none of them carrying `pressed` — a `<toggle>` that never says whether
  anything is on. The mirror of every conversion above; either the bar idiom
  gets a line in `AGENTS.md` beside the `toggle-label` one, or they go back to
  buttons.
- [ ] **Settle the nested `toggle-label` idiom before touching it.**
  `address_menu.rs:126` and `settings.rs:2580` nest a
  `<button class="toggle-label">` inside a `<toggle class="segmented-row">` —
  the same shape twice, so it reads as deliberate. Either it is the house shape
  and gets a line in `AGENTS.md`, or it is the same misuse twice.

## New tasks

**The intake.** Provided as written - by the user, or by an investigation
running alongside - and the lead vets each one and files it under a group above,
or opens a group for it. An entry sits here only until it has been read.

## Open decisions - the user's, not a worker's

None of these is work. Each is a question that has to be answered before the
work under it means anything.

**Empty as of 2026-09-03.** The four that stood here were put to the user and
answered: an address naming nothing is marked in the warning colour, a titlebar
you would join lights up, a hint inside a filter bar stays at the smaller size,
and a controller speaks **one protocol** - which is settled and written into
`AGENTS.md`, not a question.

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
