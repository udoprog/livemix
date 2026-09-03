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

**Ownership is by worker**, and how the team is arranged is in
`.claude/skills/livemix-team/` - run `/livemix-team`. Each open item names the
worker that owns it; claim an unowned one by naming yourself on it first. Only
the lead writes this file and `AGENTS.md`, and only the lead merges to main.

## New tasks

Provided as written; the lead vets them.

[Pruned as they are done and committed - the record of what landed is `git log`.]

## Open decisions - the user's, not a worker's

None of these is work. Each is a question that has to be answered before the
work under it means anything.

- ~~**The controller model: two links or three?**~~ **Settled 2026-09-02.** A
  controller has **one protocol**, and may have **many devices** connected to it,
  all speaking that protocol. Written into `AGENTS.md` as the authoritative
  statement. This unblocks D5.

  **Traced 2026-09-02, and the code already agrees — nothing to change.** The
  attachment runs through rules on ports, not through the controller:

  - `api::Controller` holds **one** `protocol`, one `control` port and one
    `mouth`, and carries no rule of its own.
  - A **rule belongs to a livemix port**, not to a controller, and is a
    *predicate* (`equals`, `matches`, `any`) rather than a link.
    `components/rules.rs`'s own module doc says it exactly: *"the rule that says
    what one channel of one livemix port connects to, and the **ports** it
    currently reaches"* - plural, and `graph_links` is a collection keyed by
    `GraphLinkId`.

  So the chain is **many external MIDI nodes -> one rule -> one control port ->
  one controller -> one protocol**, which is the user's statement exactly. Many
  devices per controller is supported today and all of them speak that
  controller's protocol, because the protocol is read off the controller and
  never off the device or the link.

  What stays retired is the *reverse* relation - one port joined to many
  controllers - which is what `Connection` was. That is a different claim and
  nothing here revives it.

- **The controller model (original text follows).** `AGENTS.md`'s *A controller owns
  its ports* says there are **two** links, that `Connection` is gone, and that
  anything mentioning a connection type is wrong. What used to stand at the top
  of this file - *The shape, as settled 2026-08-28* - specified **three**, with a
  per-connection protocol and a port heard by any number of controllers. The code
  agrees with `AGENTS.md`: `api::Controller` carries one `protocol`, one
  `control` and one `mouth`, and there is no `Connection` type anywhere in `api`
  or `livemix`. So the interviewed design was superseded by what got built, and
  that spec has been removed from this file rather than left contradicting the
  architecture document a future agent reads first.

  **What is genuinely lost, and is the actual question:** a surface half in MCU
  and half in raw MIDI, and one port satisfying a mapping on two controllers at
  once. Both were chosen deliberately in that interview. If they are still
  wanted, this is a model change (a connection type, a protocol per connection,
  the matrix cell showing which) and it wants writing as a task. If they are not,
  nothing needs doing and this entry goes.
- **Should a mistyped address be marked?** `address_field.rs` writes `mistake`
  on an address that parses cleanly and names nothing - `Standing::Absent`, the
  one case the field's own tests say is worth marking - and **no rule styles it**,
  so the marking has never shown. Found 2026-09-03 when D4's audit learned to
  read `then_some`. It is on the allowance list rather than deleted, because the
  name says what it is for. Give it a colour, or drop the class and accept that
  the field says nothing about an address that names nothing.
- **Should the titlebar you would join light up?** `.window-joining` is written,
  styled (`_window.scss:124`) and **can never render** - the guard that sets it
  is `&& tabs.is_none()`, and the condition before it is exactly the one that
  gives the window a tab strip, so the two are mutually exclusive. Proved
  2026-09-03; the working is under **D9**. The test that covers this area is
  called *a titlebar is the drop region and the body is not*, so the highlight
  reads as intended rather than abandoned. Two ways out: drop the
  `&& tabs.is_none()` and let the title light during a tab drag, or delete the
  class and its rule. **Not decided here, because it changes what is on screen
  during a drag and nobody has seen it either way.**
- **Should a danger row's glyph be red?** `menu-item.danger` set `--icon-color`
  on the *row*, but `.icon` declares `--icon-color` on itself, and a custom
  property set on an element beats the value it would inherit - so it never
  reached the glyph, whatever the comment beside it claimed. `5d0d4144` removed
  the dead declaration and kept the rendering exactly as it was, on the grounds
  that changing a colour nobody asked about is not a refactor. The removed
  comment said the row "says so in its text, in its glyph and under the hand",
  which reads like it was meant to be red and never was. If it is wanted, add
  `danger` to the glyph's classes at the five sites - `confirm.rs`, `strip.rs`'s
  `plugin-menu-remove`, `control_menu.rs`'s `control-remove`, `routing.rs`'s
  `routing-line-remove`, and `strip::MenuRow::danger` - since `.icon.danger`
  already paints it.
- **`.form-hint` shrank inside `.filter-bar`.** `.filter-bar` names 14px and
  `.form-hint` now names `$text-detail`, a ratio, so a hint inside the bar reads
  about 11px where it used to read 14px - the same size as the bar's own text.
  Arguably the improvement and arguably too small to read. Three ways out, in
  order of preference: leave it, give `.filter-bar` `1em` so the bar stops
  shrinking its subtree, or give the hint a ratio against the bar. Reaching in
  with `.filter-bar .form-hint` is ruled out.
- ~~**A labelled button in a menu row is shorter than the icon-only ones beside
  it.**~~ **Not a decision after all - fixed 2026-09-02 as D11.** The framing
  here was wrong: it offered a `min-height` on `.lane-item` or dropping the
  test's invariant, and called it a design call. Neither was needed. The cause
  was `.fill`, which is `flex: 1` with a zero basis and so grows along the
  parent's main axis: `lane-menu-import` alone sat in a bare `<menu-group>`, a
  column, where the basis becomes vertical and the button collapses to its own
  line height. Every other button using `.fill` sits in `row([...])`. Moving it
  there was the whole fix, and `row([...])` was already the established pattern
  two lines below. **A design call was on offer only because the mechanism had
  not been read** - see the `.fill` entry in `AGENTS.md`'s Conventions.

**Checked 2026-09-02 so this is a yes/no rather than the start of a search.**
The idiom already exists and already works: `class="icon exclamation-triangle
danger"` is written directly on the glyph at `main.rs:2701` and
`midi_mappings.rs:451`, so saying yes extends a live pattern rather than
introducing one. That is also the glyph D8's own selector targets, which is why
D8 did not have to wait on this.

Why it is five sites and not one: `MenuItem` already puts `danger` on the
`<menu-item>` row itself (`ui/menu_item.rs:59`), but the glyph is passed in as a
child by the caller, so the row cannot reach it. Confirmed callers are
`strip.rs:2321`, `control_menu.rs:370` and `routing.rs:2492`, plus `confirm.rs`
and `strip::MenuRow`. The separate `menu_item` helper in `context_menu.rs:201`
does build its own glyph (`classes!("icon", "menu-glyph", icon)`), so that path
is one change covering all of its callers.

**Decided 2026-09-02: yes, make them red.** So this is no longer a decision, it
is the work described above - `danger` on the glyph at `confirm.rs`,
`strip.rs`'s `plugin-menu-remove`, `control_menu.rs`'s `control-remove`,
`routing.rs`'s `routing-line-remove` and `strip::MenuRow::danger`, plus the
cheaper `context_menu.rs:201` path where the helper builds its own glyph and one
change covers every caller.

## Unverified work already on main

**Pruned 2026-09-03, on this section's own instruction.** It said to go once
D10, D11 and D12 had landed, and all three have; D1, the last thing in it still
open, closed the same day. What it recorded is in `git log` and the durable half
is under *Decisions kept*. The one line worth carrying forward: **the run that
produced a failure list is part of the finding**, because a list read a day
later describes a tree that no longer exists. That cost the better part of a
session here.


## Phases, and who has what

Set by the lead 2026-09-02. **Two workers.** The split is by crate wherever it
can be, because two sessions editing one crate is how the collisions in
`AGENTS.md` happened: **worker 1 takes the browser, worker 2 takes the server
and the wire.** Where a phase cannot be split that way it is said so explicitly.

**One item at a time.** A worker is given the next item when it reports the
last one; it is not handed a phase. **Clear your context between items** - the
reasons are in `/livemix-team`, and the short version is that a finished item's
context is re-sent on every request for the rest of the session.

**Three workers now, not two.** Worker 3 was added 2026-09-02 and has no lane of
its own - the crate split is between browser and server, and a third lane would
have to cut across one of them. So worker 3 takes items the other two are not
holding, checked for file overlap before it is given one. D6 was its first.

| Phase | worker 1 (browser) | worker 2 (server + wire) |
|---|---|---|
| ~~1. The rules become true~~ | ~~**A1**~~ landed | ~~**A2**~~ landed |
| **2. Tests that cannot fail** | ~~**D8**~~ landed; **D9** *(two left, both D5's to unblock)* | ~~**C4**~~, ~~**C3**~~ landed |
| **3. Enforce, and stop re-rendering** | ~~**A4**~~ landed | ~~**C1**~~ landed |
| **4. Stylesheet integrity, and the big split** | ~~**D4**~~ landed; **C2** *(matrix done, other files open)* | ~~**B1**~~ landed |
| **5. Frame cost, and one seam** | **A3** *(`meter.rs` done, rest open)* | ~~**B5**~~ landed; **D2** |
| **6. The rest** | ~~**B3**~~, ~~**B4**~~, ~~**B2**~~ all landed | ~~**D7**~~, ~~**D3**~~, ~~**D1**~~ all landed |

**D6 landed 2026-09-02 (worker 3)** and is pruned. It grew one finding worth
keeping: `within` as written only caught an absolute-path override, because
`Path::starts_with` compares components literally and does not resolve `..`, so
a joined path that had walked back out still read as a prefix match. It now
normalizes lexically first. The guard is still lexical by choice - it does not
follow symlinks, and the threat it is written for is a corrupted or hand-edited
database, not a hostile filesystem.

**Why this order.** Phase 1 is first because `AGENTS.md` now states two rules
the tree does not keep, and C1 in phase 3 cannot go green until both have
landed. Phase 2 is early because D8 is a test that has never been able to fail
while guarding the only signal that a request was refused - that is a hole in
the safety net, and everything after it is safer once it is closed. The splits
in phases 4-6 are last because they are moves: they are the least likely to be
wrong and the most likely to conflict with everything else, so they go when the
tree is quietest.

**Three sequencing constraints that are not negotiable:**

- ~~**C1 after A1 and A2**~~ - **satisfied and done**; all three landed
  2026-09-02.
- ~~**A4 before B3.**~~ **Satisfied**; A4 landed 2026-09-02, so B3 moves code
  that is already right.
- ~~**B5 before D2.**~~ **Satisfied**; B5 landed 2026-09-02 and D2's fix followed
  it.

**Two files take one writer at a time** and neither is scheduled for both
workers at once: `crates/web/src/components/tracks.rs` (A3 and ~~B4~~, both worker
1) and `crates/web/locales/en-US.ftl`.

**Not assigned to anybody, and why.** The four open decisions above are the
user's. **D5** is a model change that wants one of those decisions first.
**The e2e suite is the lead's**, and it is now green: 266 passed, 0 failed as of
2026-09-03. It still wants the main checkout - a worktree has no submodules, so
`trunk build` fails there and the suite cannot run at all.

## Live state

**The browser suite, as it actually stands 2026-09-02.** It began the day never
having been run. Full run this morning: **239 passed, 24 failed**. Everything
below has been diagnosed, and everything outside one cluster is fixed:

| cluster | this morning | now | what happened |
|---|---|---|---|
| `help::` | 17 | **0** | D1, closed 2026-09-03 - the fixes had already landed and nothing had re-run them |
| `mixer::` | 2 | **0** | D10's selectors, plus E1b's renamed title |
| `tracks::` | 1 | **0** | D11, a real layout defect |
| `midi::` | 2 | **0** | D10 fixed the rotary; `a_range` went with D18 |
| `sessions::` | 2 | **0** | `[data-test='mixers-open']`, fixed without ever being written up |
| `defaults::` | 0 | **0** | briefly broken by E1b's rename, fixed same day |

**D9's own additions broke four tests and all four are resolved** - two dropped
as unassertable (they pressed a button that cannot render), two repaired. Verified
green afterwards: `defaults:: routing:: logs::` 38 passed, `mixer::` 51 passed.

**E1b's rename left four stale assertions behind, in two files.** Two in
`mixer.rs`, two in `defaults.rs`, all reading *"What ... feeds"* where
`mix-group-sends` now says *"sends to"*. The lead found and fixed all four
(`21482eac`, `f81c1469`). **None was findable by the worker who wrote the
rename**: a worktree has no submodules, so `trunk build` fails and the e2e suite
cannot run there at all. The unit tests passed throughout.

**So the standing rule, learned twice today: the e2e suite is the lead's to run.**
A worker-written browser test or a rename touching l10n arrives unverified by
construction. Run it before merging, or merge knowing that - but decide, rather
than assume the green `cargo test -p web` means anything about the browser.

Rewritten 2026-09-02 after the merge. **The parked queue is gone**: `main` is at
`623d8ec0` and carries A1, A2, C4, D0, C3 and D6, merged in that order after the user
made merging a standing part of the lead's role rather than a per-session grant -
that change is recorded in `.claude/skills/livemix-team/`, which is now the
authority on it. `cargo check --workspace --all-targets` is clean on the result,
including `e2e`.

The six landed items were pruned from the groups below rather than ticked, per
this file's own rule. What they were is `git log`.

**Two consequences worth naming, because they were the reason for the queue:**

- **C1 is unblocked.** It could not go green until A1 and A2 had landed, and they
  have. It is with worker 2.
- **The browser lane is unblocked.** A1 rewrote 63 files across effectively all
  of `crates/web/src`, so every browser item collided with it while it sat
  parked. D8 is with worker 1; D9, D3, D4 and E1 are now ordinary work rather
  than rebase bait.

**B1 is now the item that wants care.** It splits `shared/shared.rs`, which A2
and C4 both edited - those have landed, so the hazard is gone, but it stays a
move and moves want a quiet tree.

**Swept 2026-09-02, late.** `main` is at `f7ffa4e4` and carries, since the
rewrite above: worker 1's A4 (`630ab34f`, cherry-picked off its branch, whose
superseded original made `memoize-toolbar-callbacks` safe to delete), worker 3's
first D5 slice (`a779f256`), and all four of worker 2's B2 splits (`9f23f500`
through `a2333501`; `window/mod.rs` at 4967 lines). A fmt commit (`f7ffa4e4`)
repairs the range-strip press that `1368f297` landed unformatted.
`cargo check --workspace --all-targets` is clean on the result, `livemix`'s undo
tests and `web`'s 249 unit tests pass, and `cargo fmt --check` is quiet. The
`help` worktree's one parked commit turned out to be already on main as
`52a61d56`, so its branch now sits at main with nothing to merge. **The e2e
suite has not been re-run on any of this** and remains the lead's to run.

**Swept 2026-09-03.** The four worktrees under `.claude/worktrees` - `help`,
`worker-1`, `worker-2`, `worker-3` - were all fully merged (`git rev-list
--count main..<branch>` zero for each) with clean trees, and have been removed
along with their branches. `git worktree remove` refuses a worktree holding
submodules, so the directories come off with `rm -rf` and a `git worktree
prune`. **There are no workers standing right now**; re-establishing them is
`/livemix-team`, and the phase table above still describes the intended split.

Landed since: **D4** (`db3ee929`), which closes phase 4's browser half. `cargo
test -p web` is 250 passing, `cargo fmt --check` is quiet. **The e2e suite has
still not been re-run** and remains the lead's to run - D4's own changes are
rendering-neutral by construction, but the backlog above predates that.

**The suite is green, 2026-09-03: `cargo test -p e2e` is 266 passed, 0 failed.**
The first unfiltered run since 2026-09-02's 239/24, and the first time it has
been all green. What closed the gap was mostly *running it*: of the 24, the 17
`help::` failures (D1) and the `midi::` and `sessions::` ones had all been fixed
by commits that landed after the run which recorded them, and nobody had asked
the suite since. **A stale failure list reads exactly like a live one**, which is
the argument for re-running before re-diagnosing rather than for any particular
fix.

One was real and new: `mixer::a_drop_region_stands_where_the_window_would_land`,
which D15 broke and which is fixed in D15's own commit rather than after it. A
dock's rendered width and its hit band are the same number written in two
places, and D15 floored only the render - so the outer 64px of a previewed dock
sat outside the band that keeps the preview up, and a pointer there withdrew the
thing it was aimed at. Written into `AGENTS.md`. **This is the case for the "look
at it" half of a run**: the arithmetic was defensible on both sides and only the
browser disagreed.

## Design work the user has asked for

**E1 is done and this section is pruned, 2026-09-03.** All six parts landed on
2026-09-02 - `b78ad8bd` (E1b, the rename), `112ed8c5` (E1c, E1d and E1a
together), `69b599d9` (E1e) and `c3085615` (E1f) - and the section was simply
never struck through, so it went on reading *"ready to be picked up as
written"* for a day after it had been written.

Checked against the tree before pruning rather than taken from the commit
subjects: `edit_bar` no longer has either of the two early returns the item was
aimed at, and now builds a `filter-bar` container holding E1d's showing-row and
a toggles-row gated on `bar_hidden`, which is E1f's *visible by default and
hideable*. `mix_view`'s global `sends_view` is gone and `feeding` is keyed by
`MixViewId`, which is E1e.

Nothing is open here. A new design ask starts a new section.


## Refactoring

Grouped, and in priority order. **Group A first**: it is the only group where
`AGENTS.md` now states a rule the tree does not keep, and a rule nobody can
follow is worse than no rule. Everything after it is ordinary debt.

Surveyed 2026-09-02. **Nothing here was built or run**, so every claim rests on
reading. Counts came from parsing the sources rather than from a bare `grep`
where a bare `grep` would have been wrong - skipping whole `#[cfg(test)]` items
instead of stopping at the first one, resolving SCSS `&-suffix` nesting, and
allowing for names built by `format!`. Two of those refinements changed an
answer materially: the browser's panic count went from about thirty-five to
seventy-four, and nine selectors that looked stale turned out to be eight
derived names and one deliberate absence check. Where an item says a number,
that is what the parse found; where it says what to do about it, that is a
judgement and the sizing beside it is an estimate.

### Group A - one rule is now true, the other is not

`AGENTS.md` gained *Panicking is banned* and *A view is called far more often
than it is written* on 2026-09-02. Both described where the project was going
rather than where it was.

**The panic ban is now true of the tree**, as of the merge: A1 cleared the
browser and A2 the audio path, and what remains is three deliberate sites in
`crates/web/src` - `main.rs:2778` and `ui/markdown.rs:124`, both documented
exceptions carrying written reasons, and `components/eq.rs:126`, filed under
*New tasks* as the one live residual. **Nothing enforces it yet**, which is C1's
whole job, so the rule is currently kept by attention alone.

**The view rule is still not true**, and A3 and A4 are what close it.

**Every line number in this file that names `crates/web/src` and predates the
merge is wrong.** A1 rewrote 63 files across effectively that whole tree, mostly
by adding or removing a `use`, which shifts everything below it by a handful of
lines - measured at about eight. D7, D8 and E1 were re-pinned against `623d8ec0`
on 2026-09-02; anything else citing that tree has not been. The `crates/e2e`
numbers are unaffected, since A1 did not touch it.

**`crates/livemix` moved too, and by more.** A2, C4 and D6 all edited it, and
C4's deletion of `set_plugin_insertion` pulled everything below it in
`shared/shared.rs` up by about 27 lines. B5 and B1 were re-pinned; B1's headline
size was wrong by the same cause. **Re-grep before acting on a
line number here**, and prefer naming the function: a name survives a merge and a
number does not.

- **A6. A controller should not name its ports; its ports should name it.**
  *(unowned, medium, model change - raised by the user 2026-09-02)* Today
  `api::Controller` holds `control: Option<PortId>` and `mouth: Option<PortId>`,
  and the ports exist separately in the ports collection. **The same fact is
  written in two places**, and everything awkward about controller ports follows
  from keeping them agreeing.

  **The evidence that this is worth doing is in `AGENTS.md` already, as two
  recorded bugs that are both synchronisation bugs:**

  - `reconcile_controller_ports` exists to make sure every controller has its
    control port, has a mouth exactly when `feedback` asks, and that a port whose
    controller has gone goes with it. That is a whole pass whose only job is
    keeping two representations in step.
  - `set_controller_config` **has to keep the stored `control` and `mouth`** when
    a browser row arrives, because a browser writes the row it holds and that row
    says "no ports" before the desk's assignment reaches it. Without the special
    case the reconcile pass made a **second pair and orphaned the first**. There
    is a regression test named for it,
    `a_stale_row_cannot_take_a_controllers_ports_away`. That bug class exists
    only because a browser can clobber a field the server owns.

  And `controllers_of(port)` (`shared/midi.rs:422`) is a **scan over every
  controller** asking each "is this yours?", because the fact only points one way.

  **The shape.** A controller is bidirectional and a port is not, so they cannot
  be one-to-one - the `Controller` row still has to exist for name, colour, order,
  protocol and `feedback`, and for a controller that has no ports yet. **What
  moves is the reference**: ports gain `controller: Option<ControllerId>`, the two
  `Option<PortId>` fields go, and the controller's ports become a lookup over
  ports rather than a stored pair. `controllers_of` becomes a field read.

  **Check before committing to it:** whether anything needs a controller's port
  identity *before* the port exists, since that is the one thing the current
  direction gives for free.

  **The gating question is answered, 2026-09-03: nothing needs a controller's
  port identity before the port exists.** Every reader of `control`/`mouth` was
  traced, and each one is asking a question a lookup answers just as well:

  - `reconcile_controller_ports` reads them only through
    `has_midi_port(held.control, Direction::Input)`, which is *"does my control
    port still exist"*. Reversed, that is *"is there an input MIDI port pointing
    at me"* - a scan of ports rather than a stored name, and no worse.
  - `held.ports()` at `midi.rs:239` is iterated to retire them when a controller
    goes; likewise a lookup.
  - `name_controller_ports(id, &moved)` names them from the controller, which
    reverses to iterating the ports that point at it.
  - `controllers_of` has exactly three callers - `state/ports.rs:353`,
    `midi.rs:71` and one test - and all three become a field read.
  - The browser never reads either field. The `.control` hits in `crates/web`
    are all a MIDI control *address* or a method of that name; not one is
    `api::Controller::control`.

  **And `set_controller_config` collapses entirely**, which is the strongest
  argument for the change. Its whole body is `incoming.control = held.control;
  incoming.mouth = held.mouth;` around a `set_config` - it exists only to stop a
  client clobbering two fields the server owns. Take the fields off the wire row
  and there is nothing to clobber, so `a_stale_row_cannot_take_a_controllers_
  ports_away` stops guarding a bug that can happen and starts guarding one that
  cannot be expressed.

  **The one cost to weigh, since it is not free.** `api::Port` gains a
  `controller: Option<ControllerId>`, so every stored port row changes shape.
  That is covered by the standing decision that stored setups are dropped rather
  than migrated, but it does mean this lands as a version bump and a desk that
  forgets its layout, which is a thing to do deliberately rather than notice
  afterwards.

  **Correction, same day: the gating question's answer is *yes*, and the entry
  above is wrong.** Something does need a controller's port identity before the
  port exists, and it is the boot restore. `application.rs:408-418` walks the
  stored controllers and calls `add_port_with_id(port, direction, Signal::Midi)`
  for each of `held.control` and `held.mouth` - **the controller row is how those
  two ports are persisted at all.** Ports are otherwise runtime state; nothing
  else writes their ids down.

  The trace above was of `shared/midi.rs`, and every reader *there* really does
  reduce to a lookup. It simply was not the whole set of readers, and the one it
  missed is the one the question was about. **Written down because the mistake is
  instructive**: "who reads this field" was answered from the module that owns
  the field, and the caller that mattered was in the crate's startup path.

  **What that does to the item.** Reversing the reference means the port needs
  its own stored row - carrying at least its id and its controller - because a
  port id has to survive a restart: stored routing crossings and graph links name
  desk ports by id, so letting the control port take a fresh id each boot would
  quietly drop whatever was routed to it. So A6 is not "move a field"; it is
  "give ports persistence, then move the field". **That is a bigger item than
  the one written above, and it should be re-scoped before anybody starts.**

- **A3. Amortize the per-frame views.** *(unowned, medium, the performance ask)*
  This is the item the new `AGENTS.md` section was written for. A view on the
  meter frame is called thousands of times a second across a desk, and these
  files allocate in it. `.to_string()` and `format!` inside a `view` body, by
  file: `settings.rs` 67, `dsp.rs` 62, `tracks.rs` 60, `rta.rs` 34,
  `midi_monitor.rs` 33, `routing.rs` 19, `midi_mappings.rs` 16,
  `controllers.rs` 13, `ui/window.rs` 12, `meter.rs` 12, `control_menu.rs` 12,
  `slider.rs` 11, `grid_menu.rs` 11, `mix.rs` 10. Separately, `classes!()` built
  in `view`: `routing.rs` 17, `dsp.rs` 13, `tracks.rs` 12 (**now spread by B4:
  `tracks/transport.rs` 4, `tracks/lane.rs` 3, `tracks/takes.rs` 3, and one each
  in `tracks.rs` and `tracks/waveform.rs`**), `strip.rs` 9, `controllers.rs` 9.

  **Two of those file names went stale within the hour, because B4 split
  `tracks.rs` on 2026-09-02.** Re-counted against `93a15c86`:

  - **`tracks.rs`'s 60 are now spread over five files** - `tracks/takes.rs` 35,
    `tracks/waveform.rs` 9, `tracks.rs` 7, `tracks/transport.rs` 6,
    `tracks/lane.rs` 3. They still total exactly 60, so nothing was lost in the
    move. **The concentration is in `takes.rs`**, which is where to start in this
    family rather than at the old file.
  - **"transport.rs" is now ambiguous and the item means the smaller one.**
    `components/transport.rs` is the transport bar - **1** site - and B4 created
    `components/tracks/transport.rs`, which has **6**. When this item lists
    `transport.rs` among the files on the sample frame it means the former.
    Write the path out in full from here on; two files in one crate now share
    that basename.

  **Do them in frame-rate order, not in count order.** What is actually on the
  sample frame is `meter.rs`, `rta.rs`, `tracks.rs`, `plugins.rs`,
  `transport.rs`; `midi_monitor.rs`, `logs.rs`, `midi_mappings.rs` and
  `midi_mapping_config.rs` are on a `Ticker` poll. `settings.rs` and `dsp.rs`
  have the largest counts and are windows that redraw on a state change, so they
  are the *last* worth doing despite topping the list.

  `meter.rs` is the worked example and the one to start on, being small and the
  most-instanced component on the desk. Its view allocates four strings per
  frame per meter, two of which never change: `data-midi={props.midi
  .to_string()}` and `data-channel={props.channel.map(|c| c.to_string())}` say
  the same thing every frame and belong in `changed` as `AttrValue`s. The two
  that do vary, `format!("height: {cover}%")` and `format!("bottom: {peak}%")`,
  are legitimate - but rounding them first would shorten the string and cut how
  often the attribute changes at all.

  **`l10n.msg` is the third cost and the least obvious.** `l10n.text` is cached -
  it resolves once per language into `Inner::resolved` and hands out an
  `AttrValue` pointer clone thereafter, so its 890 call sites are nearly free.
  **`l10n.msg` is not**: it runs Fluent formatting and returns a fresh `String`
  on every single call, because a message with placeables cannot be cached under
  its key alone. There are 135 call sites and roughly 92 of them are inside a
  `view`. In frame-rate order the ones that matter are `tracks.rs` (8 when
  counted, **now `tracks/takes.rs` 33, `tracks/lane.rs` 29, `tracks.rs` 13,
  `tracks/transport.rs` 13, `tracks/waveform.rs` 9 across the whole family after
  B4**), `strip.rs` (7), `midi_monitor.rs` (5), `mix.rs` (4) and `rta.rs` (3);
  `settings.rs` (31) and `dsp.rs` (12) are windows and are cheap by comparison.

  Where the arguments do not change every frame - a strip's name, a count that
  moves once a second - the formatted string belongs on the component, rebuilt in
  `update` or `changed` when its inputs change. Where they genuinely do change
  every frame, it is worth asking whether the reading needs to be a full Fluent
  message at all.

  **This is the one item here where a measurement is worth taking before and
  after**, per `AGENTS.md`'s *Measure before you fix, when the fix is large*. A
  browser profile over a metering desk, not a guess.

  **`meter.rs` done 2026-09-03, the worked example the item asked for.** Both
  metering components now hold what does not change instead of rebuilding it on
  every frame:

  - **`data-midi` needed no cache at all, which the item's framing missed.** It
    is a `bool`, and `to_string()` on one allocates a `String` to say "true".
    A `&'static str` says the same thing for nothing, so there is no field and
    no `changed` arm to keep in step - `said(bool)` is the whole fix. **Reach for
    a static before reaching for a cache**; a cache is what you need when the
    value is genuinely computed.
  - **`data-channel` is cached**, as `Option<AttrValue>` on the component,
    rebuilt in `changed` only when `props.channel` moves. That follows the file's
    own idiom rather than inventing one: `class` and `stops` were already held
    exactly this way.
  - `LineMeter` gained a `changed` to do it, having had none.

  So a `Meter` view went from **four allocations a frame to two**, and the two
  that remain (`data-level`, and the `format!` for the cover's height) genuinely
  vary. The output is byte-identical - `bool::to_string` is "true"/"false" and
  `usize::to_string` is what it was - so nothing in the suite could see the
  change, and `cargo test -p e2e` is 266 passed, 0 failed on the result.

  **The rounding suggestion above is deliberately not done.** Rounding `cover`
  and `peak` would shorten the strings and cut how often the attribute changes,
  but it also changes what is drawn, and a meter's smoothness is the sort of
  thing a person notices and nobody wrote down. That is a question for the user,
  not a free win. The remaining files are unchanged and the frame-rate order
  above still holds: `rta.rs`, `tracks/takes.rs`, `plugins.rs` next.

  **`rta.rs`'s constant half done 2026-09-03, and it is a small one.** `VB_W`
  and `VB_H` are compile-time constants that were being stringified on four
  sites, three of them inside the grid loops, so the analyser rebuilt "1000" and
  "300" several times a frame. They are `VB_W_TEXT` and `VB_H_TEXT` now, with a
  unit test asserting the written form still matches the number - a `const &str`
  beside a `const f64` drifts silently otherwise, and nothing else in the file
  would notice.

  **The rest of `rta.rs` is left alone on purpose.** Its other thirty-odd
  `to_string`/`format!` are per-bar and per-line values that genuinely change
  every frame - `x`, `y`, `height`, the fill colour - and turning those into
  anything cheaper is a rewrite of how the spectrum is drawn, which is the sort
  of change this item says to measure first. **The constant ones were free; the
  varying ones are the actual item and still want a profile.**

- **A4. Function components rebuild every callback, and take their children
  down with them.** *(unowned, medium, the largest single view cost found)*
  Counted 2026-09-02: **47 function components, 120 `Callback::from` sites,
  three `use_memo`, and no `use_callback` anywhere in the tree.**

  **Re-counted against `948948a9` and the item holds** - 47 function components,
  **121** `Callback::from` (one gained during the day's work), three `use_memo`,
  still no `use_callback`, and `Toolbar` still carries 25 of them itself. Noted
  because most of this file's numbers have gone stale under the day's merges and
  these did not: a count of a *pattern* survives a refactor in a way a line
  number does not, which is an argument for writing items this way where it is
  possible.

  `Callback::from` in a function body allocates a fresh `Rc` on every render,
  and `Callback`'s `PartialEq` is a pointer comparison. So a callback handed to
  a child as a prop is never equal to the previous render's, the child's props
  compare unequal, and **the child re-renders even though nothing about it
  changed**. The allocation is the small half of this; the forced subtree
  re-render is the expensive half, and it is invisible in a diff.

  `main.rs`'s `Toolbar` is the worked case and the worst one: about 25
  `Callback::from` per render, passed straight into `<MenuItem>` children as
  `onclick`. It also takes five contexts - `L10n`, `Global`, `OpenWindows`,
  `MixView`, `SurfaceView` - so it re-renders when *any* of them changes and
  rebuilds every row of the toolbar each time. Next by count: `help.rs` and
  `address_field.rs` at 8 each, `select.rs` 5, `color_input.rs` 4.

  `AGENTS.md` already said "prefer `ctx.link().callback` over `Callback::from`",
  which is the struct-component half of this rule; the function-component half
  (`use_callback`, `use_memo`) was missing and has been added beside it.

  **`Toolbar` DONE 2026-09-02** (`630ab34f`, worker 1), measured rather than
  assumed, and it turned up two Yew subtleties that make the rest of this item
  more expensive than a search-and-replace:

  - **Stabilizing the callback alone does nothing.** Every element built by
    `html!` carries a fresh `NodeRef`, and `VNode`'s `PartialEq` walks into it,
    so any row taking `children: Html` compares unequal every render whatever its
    callbacks do. A render counter showed rows still going 1 -> 3. The fix is to
    memoize the row's whole `Html` on the stabilized callback, which took it to
    1 -> 1.
  - **Memoizing can remove a retry nothing declares.** `ContextMenu` only
    measures its anchor when its props compare unequal, and its first measurement
    of a freshly mounted `Confirm` legitimately fails; the rebuilt-every-render
    callback was the only thing giving it another try. `on_forget` and
    `on_forget_cancel` are deliberately left unmemoized with a comment. Written
    up in `AGENTS.md`.

  Two real regressions were found and fixed in passing, both from `()` deps:
  `on_add_mix`, `on_add_surface` and `unmake` assumed `OpenWindows`, `MixView`
  and `SurfaceView` have `Global`'s pointer-stable identity. They do not - they
  compare structurally and read-modify-write their own snapshot, so a callback
  captured once kept computing from a stale snapshot and silently reverted later
  changes. **That is worth carrying into the rest of this item**: `()` deps are
  only safe against a context with stable identity, and most of these do not have
  one.

  **What is left of A4**: `help.rs` and `address_field.rs` at 8 `Callback::from`
  each, `select.rs` 5, `color_input.rs` 4, and the long tail. B3 can now proceed
  - it moves `main.rs` code that is already right, which is why `Toolbar` went
  first.

  Two smaller things found in the same pass, both per-render `format!` in a
  render path and both trivial: `expander.rs:39` builds `{test}-toggle` and
  `text_input.rs:80` builds `{test}-reset` on every render, to produce a string
  that only ever changes when the `test` prop does.

  **Re-counted 2026-09-03, and the item's own numbers have moved a long way:**
  48 function components, **110** `Callback::from` (from 121), **17** `use_memo`
  (from three) and **21** `use_callback` (from none). `Toolbar` is down to 14
  from 25. So the Toolbar slice and the phase-3 work between them did most of
  the visible damage, and what is left is spread thin: `state.rs` 10 (not a
  function component), `help.rs` 8, `select.rs` 5, `color_input.rs` 4,
  `context_menu.rs` 4 (not a function component), then a long tail of three and
  fewer.

  **`address_field.rs` DONE 2026-09-03**, its five top-level callbacks
  converted. The three that remain in that file are built inside a `.map()` over
  rows, and a hook cannot be called in a loop, so they stay `Callback::from` by
  construction - which is worth knowing before somebody counts the file again
  and thinks it was half done.

  **The Toolbar slice all but shipped a defect, and it is the trap for every
  remaining conversion.** `use_callback` rebuilds only when its deps change, and
  `use_state` hands back a *snapshot* of that render's value, so a memoized
  closure that reads `*handle` reads the value from the render that built it.
  `on_windows` was written as `use_callback((), ...)` around
  `windows_open.set(!*windows_open)`, which opens the Windows menu and can never
  close it - and it reads as correct, because every other way out of that menu
  sets `false` rather than toggling, so only the one press is dead. The value
  belongs in the deps, and `630ab34f` carries it that way. Setting a constant is
  safe; reading through the handle is not. Written into `AGENTS.md` beside the
  memoization rule, since roughly 110 conversions remain and this is invisible to
  the unit tests.

  **Nine more converted 2026-09-03**, in `select.rs`, `color_input.rs`,
  `text_input.rs`, `language_selector.rs`, `clock.rs`, `midi_devices.rs`,
  `address_menu.rs` and `analyzer_settings.rs`. The tree now reads **88
  `Callback::from` against 43 `use_callback` and 17 `use_memo`**, from 121
  against none and three when the item was written.

  **What is left is mostly not convertible, and counting it as remaining work
  overstates the item.** A hook cannot be called conditionally or in a loop, so
  a `Callback::from` in any of these positions has to stay:

  - **Inside a `map` over rows** - the per-row `onclick` in `select.rs`,
    `language_selector.rs`, `address_field.rs`, `controllers.rs` and the rest.
    This is most of the tail.
  - **Inside a factory closure the body calls more than once** -
    `clock.rs`'s `option`, `help.rs`'s `turn`. These read as top-level because
    they are indented as though they were.
  - **Inside a conditional** - `channel_select.rs:112` sits in an `if let Some(back)`.
  - **After an early return** - and `help.rs` is the case worth knowing.
    Its `onclose` and `ondone` are below the `return Html::default()` at
    `help.rs:82`, so converting them in place is the conditional-hook abort that
    took out seventeen tests as D1. They could be hoisted above the return
    first, the way `d3d6c246` hoisted the effects, but that is a change to the
    component whose whole test file has only just gone green, for a component
    that draws once when an overlay opens. **Not worth it**, and the reason is
    recorded here so the next reader does not rediscover the hazard the
    expensive way.

  `state.rs` (10) and `ui/context_menu.rs` (4) are the two largest remaining
  holdings and neither is a function component, so neither is this item's.

### Group B - structure: what only one person can work at a time

The team constraint already recorded in `AGENTS.md` - `components/tracks.rs`
and `en-US.ftl` take one writer - is a symptom, not a fact of nature. Four files
are large enough that any two items touching the same area serialize, and the
project runs several workers at once. Splitting them buys parallelism directly.
B5 is a different kind of structural fix and is the smallest and best-motivated
of the five; it is here rather than in Group D because it is a move, not a
repair.

Every one of these is a **move, not a rewrite**. Same items, same names, same
public surface, new files. A split that also changes behaviour cannot be
reviewed, and `AGENTS.md`'s *A conflict-free rebase is not evidence that it
compiles* applies to all of them.

- **B2. `crates/web/src/ui/window.rs`, 7122 lines.** *(unowned, medium)* Three
  concerns that barely reference each other: the routing-window vocabulary
  (`RoutingEnd`, `RoutingAxis`, `RoutingKind`, `RoutingSignal`, `RoutingSide`,
  `RoutingFilter`, `RulesFilter`); the stored-layout encoding (`StoredLayout`,
  `StoredWindow`, `StoredFilter`, `StoredSection`, `StoredConfigTarget`,
  `StoredEffect`, `DecodedLayout`); and the drag, resize and dock geometry
  (`Drag`, `DragRect`, `DragLayout`, `Aim`, `Resize`, `DockResize`,
  `StackResize`, `DockTarget`). `OpenWindows` and `WindowKind` stay put and are
  what the rest of the tree imports.

  **Re-measured 2026-09-02, and the item's original line ranges were wrong in
  both directions** - they have drifted with the day's merges, and more
  importantly they described only about half the file:

  | region | where | size |
  |---|---|---|
  | routing vocabulary | `RoutingEnd` 62 to `RulesFilter` 645 | ~600 |
  | `OpenWindows`, `WindowKind` | 39, 889 - **stay** | ~500 |
  | stored layout | `StoredLayout` 1553 to `DecodedLayout` 2075 | ~520 |
  | drag/resize/dock types | `Drag` 2117 to `DockTarget` 2248 | ~500 |
  | **`impl WindowManager`** | **2763-4782** | **2019** |
  | **`impl Component for WindowManager`** | **4784-6049** | **1265** |

  **The two `WindowManager` blocks are 3284 lines and the original item does not
  mention them at all.** Moving the three named clusters out therefore takes
  roughly 1600 lines off a 7122-line file and leaves the largest thing in it
  untouched - worth knowing before anyone calls this done. The clusters are still
  the right first move, because they are genuinely self-contained and the
  stored-layout half is where a format mistake is expensive; but a second pass at
  `impl WindowManager` is the part that actually shrinks the file, and it should
  be planned as its own commit rather than discovered halfway through.

  Do not trust the line numbers above either - re-grep the type names. This is
  the second time today an item's numbers went stale under a merge.

  **`impl WindowManager`'s 71 methods sorted 2026-09-02**, the same way B4's were
  - that sort turned B4 from an expected two commits into one, because the
  boundaries were settled before anyone opened the file. Sort by what each method
  is *about*, not where it sits:

  - **layout persistence** (the half worth doing first, where a format mistake is
    expensive): `apply_layout`, `load_layout`, `persist_layout`, `persist_window`,
    `persist_dock`, `persist_dirty`, `dirty_all`, `shipped`, `prune`, `forget`,
    `publish_open`, `remember_docked_geometry`, `mark_arranged`, `misplaced`
  - **docking and geometry**: `dock_width`, `dock_reserved`, `dock_target_at`,
    `dock_offered`, `dock_for`, `place_in_dock`, `docked_stacks`,
    `present_windows`, `shares_in`, `shares_around_drop`, `float_size_hint`,
    `float_geometry`, `float_at`, `contain_floating`, `measure_for_drag`,
    `stays_put`, `tab_target_at`, `join_group`, `group_members`,
    `maximized_group`, `set_group_ui`, `front_of`, `raise`
  - **rendering**: `render_window`, `render_tabs`, `window_menu`, `window_tools`,
    `window_icon`, `window_title`, `config_name`, `session_name`,
    `config_actions`, `inspector_button`, `raw_button`, `clear_filter`
  - **window identity and lookup, probably staying**: `find`, `find_or_create`,
    `find_slot`, `window_ref`, `tab_ref`, `title_ref`, `window_key`, `ui`,
    `ui_mut`, `set_ui`, `aim_of`, `kind`, `close_window`, `open_analyzer`,
    `close_rta`, `rta_active`, `plugin_section`, `window_toggled`,
    `window_routing_open`, `config_aim`, `config_exists`, `session_aim`

  **Check this sort mechanically before trusting it** - diff the names you find
  against the names listed here, the way B4 was done. That is how three methods
  missing from the lead's B4 sort were caught, one of them the most central
  method of its own group.

  The stored-layout half is the one worth splitting first: it is where a format
  change lands, and a format change is exactly what a second worker collides
  with.

  **Landed 2026-09-02, four commits (`9f23f500`, `29c604ec`, `7d6b8332`,
  `a2333501`)**: the routing vocabulary, the stored-layout encoding, the
  drag/resize/dock geometry, and - ahead of the item's own order, because the
  block was already prepared in the worktree - the fourteen layout-persistence
  methods of `impl WindowManager`, now `window/layout.rs`. `mod.rs` sits at
  4967 lines and `OpenWindows`/`WindowKind` stayed put as required. What
  remains is the second pass this item already predicted: the rendering and
  identity halves of the two `WindowManager` blocks, planned as their own
  commit rather than discovered halfway through.

  **Second pass landed 2026-09-03: the rendering half is now `window/render.rs`,
  989 lines.** The twelve methods the sort names - `render_window`,
  `render_tabs`, `window_menu`, `window_tools`, `window_icon`, `window_title`,
  `config_name`, `session_name`, `config_actions`, `inspector_button`,
  `raw_button`, `clear_filter` - moved as one block, 968 lines of code motion and
  no other change. Five of them are called from `mod.rs` and became
  `pub(super)`; the other seven were already private to the group, which is a
  fair sign the sort was cut in the right place.

  **`mod.rs` is 4012 lines**, from 4978. What is in it now: `impl WindowManager`
  at 905-1652 with **45 methods** (from 57), `impl Component for WindowManager`
  at 1653-2924, and about 1090 lines of tests. The sort was checked mechanically
  against the file before anything moved, as this item insists, and all twelve
  names were there.

  **What is left of B2 is the identity group, and it should stay.** `find`,
  `find_or_create`, `ui`, `kind`, `window_key` and the rest are what
  `impl Component` reaches for constantly; moving them buys a smaller file and
  costs the reader a hop on every lookup. The remaining size is the `Component`
  impl and the tests, and neither is a cluster that can be lifted out.
  **Treat B2 as done** unless somebody wants the tests in a file of their own,
  which is a different question from the one this item asked.

  `cargo test -p e2e` is 266 passed, 0 failed on the result.

### Group C - guards, so the next one is caught rather than read

Three of the defects found this year were dead CSS or dead selectors, found by
reading rather than by any gate. `AGENTS.md`'s *Nothing gates what a stylesheet
means* is the standing note; these are the two things that would change it.

- **C2. Finish the hierarchy-selector sweep.** *(unowned, medium, wants eyes on
  the rendered page)* Roughly 140 child selectors remain: `_matrix.scss` 33,
  `_input.scss` 20, `_mix.scss` 17, `_controls.scss` 15, `_plugins.scss` 10,
  `_midi_monitor.scss` 9, `_help.scss` 8, `_surface.scss` 7. Each is a rule whose
  meaning depends on markup somewhere else, and the failure mode is silent: the
  selector stops matching and nothing anywhere goes red.

  `9acc5e56` deliberately left two - `.menu-row > .rotary` and `menu-identity`'s
  own children - on the grounds that they are layout whose result cannot be
  checked without looking at it. That judgement holds for most of what is left,
  which is why this is not a sweep. Take one file, convert it, and screenshot the
  surfaces it draws. `_matrix.scss` is the largest holding and the matrix has the
  best e2e coverage, so it is the one where a mistake is most likely to be
  caught.

  The technique for a shared child that has to differ in two places is a custom
  property handed down by the parent (`--menu-glyph`, `--lead-edge`), written up
  in `AGENTS.md`.

  **`_matrix.scss` sorted 2026-09-02, and it is not 33 of one thing.** It holds
  **16 explicit `>` child selectors** (the item's larger count must include
  descendant forms), and they split sharply by how dangerous each is:

  - **Seven are uniquely named and close to mechanical**: `> .matrix-open`,
    `> .matrix-filter-name`, `> .matrix-actions`, `> .chain-power`,
    `> .icon.matrix-kind`, `> run-band.effect`, `> line-meter`. Each names
    something specific to the matrix, so giving the child a class of its own is a
    rename rather than a judgement.
  - **Five are generic names that the child selector is genuinely
    disambiguating**: two `> run-name`, `> run-band`, `> .name`, `> .meter`.
    These need the parent to say which one it means - the custom-property
    technique above, or a class that carries the context.
  - **Four are `> .icon`, and those are the whole risk.** `"icon` appears **193
    times** in `crates/web/src`. A `> .icon` rule is doing real work: it styles
    the matrix's own glyph and nothing else, and converting it wrong either
    silently stops matching or leaks matrix styling into 193 other places.
    **Do these last, one at a time, and screenshot after each.**

  That ordering is the actual value here: the seven mechanical ones can go in one
  commit with a screenshot at the end, and the four `.icon` ones are four
  separate decisions wearing the same spelling.

  **Re-read 2026-09-03, and the "seven mechanical" split does not survive
  contact.** The item sorted `_matrix.scss`'s child selectors by whether the
  child's name is unique, on the reasoning that a uniquely named child does not
  need its parent and so the `>` can simply go. Checked one at a time against
  the markup, **not one of the seven is a plain flatten**, and they fail in two
  different ways.

  **Three of the names are not unique at all**, which the item did not check:
  `matrix-filter-name` is also written by `mix.rs` (E1f copied the filter bar's
  shape into the mixer's own bar), `chain-power` is written by `strip.rs` and
  styled in `_mix.scss` as well as here, and `line-meter` is styled in three
  stylesheets.

  **Two of those three do leak and one does not, checked properly 2026-09-03 -
  an earlier version of this note had all three wrong the same way.**
  `chain-power` really does carry two treatments (`_matrix.scss` twice and
  `_mix.scss:539`) and `line-meter` is an element name styled in three
  stylesheets against different ancestors, so the parent is disambiguating in
  both. **`matrix-filter-name` is not one of them**: all three of its sites -
  `mix.rs:549`, `routing.rs:2658` and `:2684` - are direct children of a
  `.matrix-filter` button, because the mixer reuses the whole pill rather than
  just the word. The mixer therefore *already* receives the rule, and flattening
  it changes nothing. Not-unique and context-dependent are different questions,
  and only the second one matters.

  **The other four are uniquely named and the `>` is still load-bearing**, which
  is the more interesting half. `.matrix-cell[data-slot="line"], [data-slot="head"]
  > .matrix-open` styles the ellipsis *when it sits directly in a cell*; the same
  class also sits inside `<div class="matrix-actions">` at `routing.rs:2128`, via
  the same `ellipsis` call, and is deliberately not styled there. Flatten it and
  the actions group's ellipsis silently gains `flex: 0 0 auto`. `.matrix-acts-col
  > .matrix-actions` is the same shape - the parent is the *condition* (this
  cell is a column), not a coordinate. So is `> .icon.matrix-kind`, whose three
  rules place the glyph by the cell's `data-slot` and `data-axis`.

  **So the real technique is the one this item already names, and it is needed
  for all of them rather than for five.** Where the parent carries a condition,
  the condition has to move onto the child - a modifier class the render writes,
  or a custom property the parent hands down (`--menu-glyph`, `--lead-edge`).
  There is no subset that can go in one commit without touching `routing.rs`.
  **That also means the ordering advice above is wrong**: `_matrix.scss` is not
  the safe place to start, because every conversion in it is a markup change as
  well as a stylesheet change.

  **First conversion landed 2026-09-03, and it is the technique working as
  described.** `.matrix-acts-col > .matrix-actions { flex-direction: column }`
  is gone; the actions `<div>` now carries `matrix-actions-col` when the run is
  on the *To* axis, and `.matrix-actions-col` holds the declaration. The
  condition the parent was standing in for is just `axis == RoutingAxis::To`, so
  `acts()` computes it in the same `match` that already picks the cell's class
  and hands it down as a boolean.

  **Verified by looking, since nothing in the suite reads this class.** The
  `routing-matrix` shot after the change shows the *To* axis with its ellipsis,
  expand and plugin glyphs stacked in a column and the *From* axis with the same
  three in a row - which is what the old rule drew. `cargo test -p e2e` is
  unaffected either way, and **that is the point**: this is precisely the class
  of change no test can catch, which is why the item asks for eyes.

  **Three down 2026-09-03**, and they came out as three different shapes, which
  is the argument against ever treating this as a sweep:

  - `.matrix-acts-col > .matrix-actions` - the parent was standing in for
    *state* (this run is on the To axis), so the state moved onto the child as
    `matrix-actions-col`.
  - `.matrix-cell[data-slot=...] > .matrix-open` - the parent was standing in for
    *placement*. The same `ellipsis` call renders into a cell and into
    `.matrix-actions`, and only the first was styled, so `ellipsis` and
    `ellipsis_void` now take the placement as an argument and write
    `matrix-open-fixed`. **That one is a markup change to a shared function**,
    which is exactly what this item warned would be needed.
  - `.matrix-filter > .matrix-filter-name` - the parent was standing in for
    *nothing*. Every site is already inside a `.matrix-filter`, so the `>` was
    load-bearing only in appearance and the rule flattened with no other change.

  - `> .icon.matrix-kind`, all three rules - the parent was standing in for the
    *axis*, and the icon is only ever drawn in a head cell, so `head_icon` takes
    the axis and writes `matrix-kind-from` or `matrix-kind-to` beside
    `matrix-kind`. **Checked the cascade before flattening**, because the new
    `.matrix-kind` is a weaker selector than the scoped one it replaces: nothing
    else sets `position` on `.icon` (`_icons.scss` has only `mask-position`), so
    the absolute placement still lands even though `icons` is imported after
    `matrix`. That check is the part worth copying, not the edit.

  **What is left is the two genuinely shared names** - `chain-power`, which
  really does carry different treatments in `_matrix.scss` and `_mix.scss`, and
  `line-meter`, an element name styled in three stylesheets against different
  ancestors. Those want the custom-property technique rather than a class.
  Nothing here generalises into a sweep.

  **Where the remaining ones actually live, read 2026-09-03 so the next pass
  does not start by finding this out.** They are not scattered - they are one
  nested block. `.matrix-cell[data-slot="line"] > run-band` opens at
  `_matrix.scss:478` and inside it sit `> run-name`, `&.effect > .chain-power`,
  `&.effect > .name`, and further down `> line-meter` and `> .meter`. So the
  five "generic names that the child selector is disambiguating" and two of the
  `.icon` rules are **children of one structure**, and converting any one of
  them in isolation means reasoning about the same block again.

  **That makes this a single sitting rather than a queue of small commits**, and
  it wants the effect band drawn on screen while it happens: an effect slot is
  the one case where `run-band` carries a power button and a name at once, and
  it is what `&.effect` exists for. The four already done were separable
  precisely because they were *outside* this block.

  **The `run-band` block is converted too, 2026-09-03, and it taught the thing
  worth carrying to the rest of C2.** `> run-name`, `&.effect > .chain-power`,
  `&.effect > .name`, `> line-meter` and `> .meter` are gone; the band's name is
  `run-band-name`, the head's is `head-name`, the effect's two controls are
  `run-effect-power` and `run-effect-name`, and the meters are `run-meter-line`
  and `run-meter-column` - the element already encodes the axis, since `band()`
  picks `LineMeter` for *From* and `Meter` for *To*.

  **Two of those broke the page and the suite could not see it.** A scoped
  selector wins on specificity; a bare class competes on *order*, and
  `_mix.scss` is imported after `_matrix.scss` with `.meter { position: relative }`
  and `.chain-power { @include bare-button; }` at the same weight. So the To-axis
  meters stopped being absolute and the power button grew until the effect's name
  was squeezed to nothing - **through a green 267/0 run, twice**. Both are fixed
  by compounding onto the class that must be beaten
  (`.meter.run-meter-column`, `.chain-power.run-effect-power`), which is still a
  single-element selector. Written into `AGENTS.md`.

  **How it was caught, since that is the reusable part**: screenshot
  `routing-effect-slot`, then `git show origin/main:<file>` the two files back,
  screenshot again, and compare. Guessing from an old screenshot taken at a
  different commit wasted a round - the seeded port colours differ every run and
  make two shots look unlike each other for reasons that do not matter.

  **The `> .icon` rules are done too, 2026-09-03 - three of the four.** They
  were called "the whole risk" because `.icon` appears 193 times, and that is
  exactly why each converted class is **compounded**: `.icon.matrix-filter-icon`,
  `.icon.matrix-filter-act-icon`, `.icon.matrix-open-icon`. A bare
  `.matrix-filter-icon` would have lost `height` to `_icons.scss`'s own
  `.icon { height: 100% }`, which is imported after `matrix` at equal weight -
  the same trap as the meters, and the reason the compound is not optional here.

  **The fourth is `.matrix-col > chain-slot.turned > .icon` and it should stay.**
  The icons inside a `chain-slot` are written by `strip.rs`
  (`chain-power`, `chain-remove`), and what the rule is reacting to is that the
  slot is *in a matrix column and turned* - which the strip cannot know and has
  no business knowing. This is the case `AGENTS.md`'s custom-property technique
  is actually for, and it would mean giving the global `.icon` a `var()` for one
  matrix rule. **Left as a child selector deliberately**: the parent really is
  the thing carrying the information.

  **`_matrix.scss` is down from 33 child selectors to 12**, and the twelve that
  remain are structural rather than stand-ins: `.matrix-row > .matrix-cell`,
  `.matrix-cell > chain-slot`, `> run-band`. In those the direct-child
  relationship *is* the meaning - grid placement - which is what `>` is for.
  **C2's matrix half is finished.** What the item says about other files
  (`_input.scss` 20, `_mix.scss` 17, and the rest) is untouched and unmeasured.

### Group D - defects with a diagnosis already done

Not refactors. They are here because each has had the expensive half of the work
done and would be cheap to pick up.

- **D2. A crossfaded take draws every one of its waveforms blank.** *(unowned,
  medium, **still open - the reported case is not explained**)* Reported
  2026-08-31 against the desk's own database.

  **A real defect in this area was found and fixed on 2026-09-02** (worker 3,
  merged): `Cache::window` read `from`/`to` as if they were counted in the
  file's own bucket, when the client counts them in the bucket it *asked* at.
  The two agree until `PeakWriter::decimate` doubles a take's persisted bucket
  past `LIVE_MAX_BUCKETS` (~33.5M frames), after which the indexing lands on or
  past the end of the data and answers empty - and an empty answer draws flat and
  sticks. Proven with a unit test over a `Peaks` built with `bucket: 128`, and
  shown to be algebraically a no-op when `want == stride`.

  **That fix does not explain this report, and the item stays open because of
  it.** The reported recording is 670,976 frames - nowhere near the ~33.5M needed
  to decimate, so it cannot have taken that path. Worker 3 modelled the whole-take
  and scrolled views for the exact shape given (3 parts, one recording, offsets 0,
  504945 and 884186) and could not derive an empty response from any of them.
  So either there is a detail of the original capture not in the report - a much
  higher sample rate, or a take that was longer and later trimmed - or **there is
  a second trigger nobody has found**. Do not close this on the fix that landed;
  that is exactly the coincidence it would be easy to mistake for a cause.

  **That evidence was gathered 2026-09-02, and it rules the fix out.** The take is
  still on disk: `~/.local/share/livemix/tracks/20260831T093409-2uU_lRXw3Fo.wav`
  is **5,367,876 bytes**, exactly the size the report names, with its sidecar
  beside it at 419,425 bytes. The sidecar's header reads `03 00 40 01 02 ...`,
  and `Peaks` is `{ bucket: u32, channels: u8, levels }` - so `0x40` is
  **bucket 64**, which is `PEAK_BUCKET`, with 2 channels.

  The size corroborates it independently, which matters because the header read
  is an inference about musli's framing rather than a decoder run. At bucket 64 a
  670,976-frame stereo take has 10,484 finest buckets and a pyramid of roughly
  335,000 bytes raw; at 128 it would be about 168,000 and at 256 about 84,000.
  The file is 419,425. **Only bucket 64 is anywhere near.**

  **So the take was never decimated, and the merged fix cannot explain this
  report.** Worker 3's reasoning was right and is now confirmed from the data
  rather than from the arithmetic alone. **There is a second trigger and nobody
  has found it.** Whoever picks this up starts from a take known not to be
  decimated, which removes the whole bucket-unit family from the search - and
  should look next at the asking side, where D13 lives: an empty answer that gets
  recorded as fulfilled looks exactly like this and has nothing to do with
  buckets.

  **That second trigger was found, and D13 very likely closes this - 2026-09-02.**
  The chain runs end to end: `Cache::window`'s early guard
  (`directory.is_empty()`) answers `Some` with **zero samples at the asked
  bucket** when a client asks before the tracks directory is set, which worker 3
  demonstrated with a livemix test rather than argued. Before D13 the client
  absorbed that as a real answer, recorded the ask as drawn, and never asked
  again - a permanent blank on a take that is perfectly intact, needing no
  decimation. `resolved()` (`tracks.rs:290`) now retries exactly that case, empty
  **and** at the asked bucket, capped at five, while trusting a bucket mismatch
  at once.

  **Why "very likely" and not closed.** The reported session is gone, the take
  has since read correctly, and nobody watched the original failure. **Reopen on
  a fresh sighting rather than assuming it survived** - and if one appears, the
  first thing to check is whether the lane retried at all, since that now
  separates this cause from any other.

- **D5. What names a retired take.** *(unowned, large, model change)* The last
  open one of the six ways a recording could go missing. A removed take is named
  by an undo step and by nothing else, so **its lifetime is a history depth**:
  past `UNDO_DEPTH` (64) the step naming it falls off the end and the audio is
  orphaned. Everything else in that audit is closed - all six now set the file
  aside with a note rather than unlinking it, and all six say what they cost at
  the moment they cost it, so **this is no longer data loss**; it is a model that
  cannot express what it is being asked to.

  **Decided by the user 2026-09-02: a retired-takes list of its own.** Not a
  reference count and not undo steps pinning what they restore. So a set-aside
  recording is named by a first-class list, independent of undo entirely -
  anything in the list is named and safe, anything not in it is genuinely
  unreferenced, and the lifetime stops being a history depth. That also gives
  somewhere to browse and restore from, which neither of the other shapes does.

  Two things follow that are worth settling early rather than discovering: what
  puts an entry *into* the list (all six set-aside paths, presumably) and what
  ever takes one *out*, since a list nothing removes from is a leak with better
  manners. Say what you intend for both before writing the model.

  **First slice landed 2026-09-02 (`a779f256`)**: a take named only by an undo
  step is retired the moment that step falls off the history's end, under a new
  `RetiredPass::Forgotten` shown as *Too old to undo*, instead of waiting for
  the next sweep to find it. Of the two questions above this answers one: undo
  eviction is a path *into* the list alongside the six set-aside paths, and
  taking an entry *out* remains the explicit remove-from-disk action. The
  lifetime stops being a history depth in effect rather than in model, so the
  item stays open until that is judged done.

  ~~`20260829T210128-5Pu2SG0o-z8.*` is deliberately left in `removed/`.~~
  **Deleted 2026-09-02 on the user's instruction** - unreferenced, and the
  startup pass would only set it aside again. The other recording in `removed/`
  (`20260829T210118-Y3aaN85oOhc.*`) is untouched.

- **D9. Twenty-eight selectors are only ever asserted at count zero.** *(unowned,
  medium, a reading pass)* D8 is one of them, found by checking them. The suite
  has been green-by-accident this way twice before, which is why `AGENTS.md`
  says *a count that can only ever be zero proves nothing - assert the positive
  case in the same test*. These are every place that pattern recurs, crate-wide,
  with no positive assertion on the same selector string anywhere:

  `dsp.rs` CLOCK_BAR; `help.rs` MARKS; `logs.rs` DEBUG_LINE; `matrix.rs`
  BUS_LINES, DEVICE_LINES, FROM_HEAD, IN_LINES, TO_HEAD; `midi.rs`
  CONTROL_MAPPINGS, TRAFFIC_ADD, TRAFFIC_ROW; `mixer.rs` DROP_REGION, JOINING,
  SOURCE_TAP; `routing.rs` AXIS_IN_BAR, BAR_IN_MATRIX, CONFIG_CONTROL_PORT,
  CONFIG_FEEDBACK_PORT, FROM_DEVICES, FROM_DEVICE_LINE, TO_DEVICES,
  TO_DEVICE_LINE; `settings.rs` RETIRED_REMOVE_ALL, RETIRED_ROW; `tracks.rs`
  GHOST.

  **Thirteen of the original 28 are now read, including every compound one,
  which is where this item said to start.** One defect, twelve cleared.

  Cleared, each checked for co-occurrence rather than for the tokens existing
  separately - that distinction is the whole point, since `.plugin-param` and
  `plugin-param-gate` both "exist":
  `CLOCK_BAR` (`classes!("dsp-health-bar", family.key())` puts both on one
  element, `dsp.rs:1588`); `MARKS` (`VTag::new("mark")` carrying `help-hit`,
  inside `<help-body data-test="help-body">`); `DEBUG_LINE`
  (`<div class="log-line" data-level={line.level.key()}>`, one element);
  `CONFIG_CONTROL_PORT` and `CONFIG_FEEDBACK_PORT` (`<Channel data_test={test}>`
  renders `<channel data-test=..>`, `channel.rs:84`); and the six
  `routing-line`/`routing-head` triples, where `data-axis` and `data-kind` sit on
  the same element as the `data-test` and `RunKind::test` really does yield
  `"bus"` and `"device"` (`routing.rs:162-166`) - note `line_kind` reads as
  though it only ever returns `"effect"` and does not: it delegates to
  `run.kind.test()` unless the line has a slot.

  Also cleared: `TRAFFIC_ROW` (the `.form-label` is placed inside
  `<div data-test="midi-devices-row">` as `{label}`, `midi_monitor.rs:751-757` -
  note the class is written above the row in the source and is still a child of
  it); `BAR_IN_MATRIX` and `AXIS_IN_BAR` (the filter bar renders inside the
  element carrying `data-test="routing-matrix"`, and the axis inside the bar);
  and `DROP_REGION` and `GHOST`, whose single classes are both present.

  **Two more found 2026-09-02, and the lead's own audit had missed them.**
  `routing.rs` FROM_DEVICES and TO_DEVICES **can never render**. The only thing
  emitting those ids is the `kind` closure at `routing.rs:2614`, and its sole
  caller is the map at `:2737`, which filters `RoutingKind::Devices` out:
  `!matches!(which, RoutingKind::Devices) && offered(axis, which)`. So the button
  does not exist in any state.

  **Why the audit missed them is the useful part.** They were set aside as "pure
  `data-test` singles, largely covered by the 347-value audit" - and that audit
  did resolve them, because `ui/window.rs:290-291` genuinely contains both
  strings. **But containing a string and being able to render it are different
  things**, which is exactly the distinction that caught GATE_ROW two hours
  earlier. The blind spot the item was written to warn about was reproduced by
  the person writing it. A `data-test` audit that only asks "does this literal
  appear" cannot see an unreachable render path.

  **The reading pass is done. Three defects in twenty-eight, not one.** What remains is not
  reading but writing: every cleared selector is a legitimate absence check that
  still has no positive counterpart, so the work is now the cheap improvement this
  item already names - drive the state that makes each appear, assert it, then
  assert it goes away. That wants a browser and belongs with a worker. `TRAFFIC_ADD`
  is the one to leave alone: it is deliberate, documented, and has no positive
  case available by design.

  **Three of the original 28 were resolved as follows.**

  - `rules.rs` ERRORS - **was** the defect; fixed as D8, which also added the
    positive case.
  - `matrix.rs` LINK_ON (`[data-test='routing-link-cell'] .link-toggle.on`) -
    **can match, so the assertion is legitimate.** `LinkToggle` renders
    `"link-toggle on"` and `"link-toggle on by-rule"` (`link_toggle.rs:31-32`)
    and is rendered inside the element carrying `data-test={cell.test()}`, which
    is `"routing-link-cell"` for `Cell::Link`. It wants a positive assertion, not
    a fix.
  - `dynamics.rs` GATE_ROW (`.plugin-param[data-control$='/gate']`) - **cannot
    ever match. This is a second D8.** The `gate` parameter exists only in
    `EXPANDER_PARAMS` (`dsp/descriptor.rs:721`), and for an Expander
    `plugins.rs:479` filters `expander::GATE` *out* of the generic parameter rows
    so it can be drawn as a chip instead: `<button class="chip plugin-param-gate"
    data-test="plugin-gate">` (`plugins.rs:955-961`). A class selector matches
    whole tokens, so `.plugin-param` does not match `plugin-param-gate`. No
    plugin without a gate parameter can supply one either. **The selector the
    test wants is `[data-test='plugin-gate']`** - and once it is pointed there,
    the same question applies again: drive the gate on and assert it appears
    before asserting it is gone.

  **Most of these are probably fine** and this is not a list of 28 defects. Every
  one of their selectors names something the application can render, which is
  already better than ERRORS managed, and asserting a thing is absent right now
  is a legitimate check. `TRAFFIC_ADD` is deliberate and documented. The work is
  reading each one and asking the single question that caught D8: *can this
  selector match, ever, in any state?* The compound ones are where to start,
  since they need a class and an attribute to co-occur on the same node -
  `LINK_ON` (`.link-toggle.on`), `GATE_ROW`
  (`.plugin-param[data-control$='/gate']`), and the four
  `routing-line[data-axis][data-kind]` triples.

  Where the answer is yes, the cheap improvement is to assert the positive case
  in the same test - drive the state that makes it appear, then assert it goes
  away. That is what turns an absence check into a check that can go red.

  **Audited mechanically 2026-09-03, which turns "what remains is writing" into
  a list of eleven.** Every one of the 26 names was read out of
  `crates/e2e/tests/e2e/*.rs` and scored on whether anything anywhere asserts it
  at a non-zero count or reaches for it with `find_all`/`find_one_by`/
  `wait_texts`. **Fifteen now have a positive counterpart** and are done:
  `CLOCK_BAR`, `TRAFFIC_ROW`, `DROP_REGION`, `SOURCE_TAP`, `LINK_ON`, `MARKS`,
  `DEBUG_LINE`, `BUS_LINES`, `DEVICE_LINES`, `FROM_HEAD`, `IN_LINES`, `TO_HEAD`,
  `FROM_DEVICE_LINE`, `TO_DEVICE_LINE`, `GHOST`.

  **Eleven are still asserted only at zero, and four of those are right to be.**

  - `TRAFFIC_ADD` - deliberate and documented, as this item already said.
  - `FROM_DEVICES` and `TO_DEVICES` - **not the defect this item recorded them
    as.** They are the claim that the devices *switch* is gone, and the positive
    counterpart is asserted three lines away in the same test:
    `the_signal_switches_stay_on_the_bar` reads `DEV_LABEL` at 2 and the two
    signal switches at 1. The pairing is on a different selector, which is what
    the mechanical audit cannot see and a reader can. Re-checked against the
    tree: `RoutingKind::test` is still only reached from the map at
    `routing.rs:2735`, which filters `RoutingKind::Devices` out, so the finding
    that they cannot render holds - it is the *conclusion* that was wrong.
  - `AXIS_IN_BAR` and `BAR_IN_MATRIX` - the same shape. They say the filter bar
    did not stay inside the grid and the axis word did not ride up out of it,
    and `AXIS_ON_GRID` and `FILTER_BAR` carry the positive halves.

  **So the actual remaining work is two** (it was six; `CONTROL_MAPPINGS`,
  `CONFIG_CONTROL_PORT` and `CONFIG_FEEDBACK_PORT` were done below, and
  `JOINING` turned out to be a defect rather than a missing test), each wanting a
  browser to drive the
  state that makes it appear: ~~`CONTROL_MAPPINGS`~~ (`midi.rs`), ~~`JOINING`~~
  (`mixer.rs`, asserted at zero three times), `CONFIG_CONTROL_PORT` and
  `CONFIG_FEEDBACK_PORT` (`routing.rs`), and `RETIRED_REMOVE_ALL` and
  `RETIRED_ROW` (`settings.rs`, which want a retired take and so are really D5's
  to unblock).

  **How it was scored, so it can be redone rather than re-argued.** For each
  const name, read every `wait_count(<anything containing the name>, N)` out of
  the test sources and collect the `N`s, then separately look for the name under
  `find_all`, `find_one_by`, `wait_texts` and friends. Zero-only means the first
  set is `{0}` and the second is empty. That is a throwaway twenty lines and is
  not worth keeping in the tree; what is worth keeping is the warning that **it
  cannot see a pairing written on a neighbouring selector**, which is exactly
  what it got wrong about the four above.

  **A fourth defect, found 2026-09-03 while writing the first positive case.**
  `CONTROL_MAPPINGS` is `[data-test='control-midi-mappings']`, and **nothing in
  the tree ever carried that `data-test`**. The string exists exactly twice: as
  an l10n message key in `en-US.ftl`, and as the argument to
  `self.l10n.text("control-midi-mappings")` in `control_menu.rs`. So the
  selector could never match, and `wait_count(CONTROL_MAPPINGS, 0)` had been
  passing for free.

  **This is the third time the same blind spot has cost something**, and the
  first two are written up above: `containing a string and being able to render
  it are different things`. Here it is worse than for `FROM_DEVICES`, because
  the string is not even the same *kind* of thing - a message key and a
  `data-test` name happen to be spelled alike, and any audit matching on text
  clears it. The reading pass cleared it for exactly that reason.

  **Fixed by making the selector true rather than by deleting it**, since the
  label is a real thing a test should be able to find: `<menu-label>` now
  carries `data-test="control-midi-mappings"`. That is a new hook - no other
  `menu-label` in the tree has one - and it is justified because the assertion
  is now a real check on both sides.

  **And the positive case went in where the state already existed.**
  `a_controls_mappings_are_cleared_from_its_own_menu` already learns a mapping,
  reopens the menu, clears it and reopens again, so the label goes 0 -> 1 -> 0
  across a test that was already there; no new test was needed. **Confirmed it
  can go red**: with the `data-test` removed again the middle assertion times
  out, which is the check `AGENTS.md` asks for and the one that would have
  caught this selector years earlier.

  **A fifth, and this one is a live feature that never fires. `JOINING`
  (`.window-joining`) can never render**, proved 2026-09-03 while trying to write
  its positive case. `render.rs` sets it as

      let joining = matches!(self.dock_target,
          Some(DockTarget::Tab { group, .. }) if group == Group::of(id, &ui))
          && tabs.is_none();

  and the two halves are mutually exclusive. `mod.rs` computes `dropping` at
  `:2652` and `:2788` under *exactly* the first condition - `dock_target` is a
  `Tab` whose group is this window's - and `render_tabs` returns `Some` whenever
  `dropping.is_some()` (`render.rs:846`). So the moment the first test passes,
  `tabs` is `Some` and `tabs.is_none()` is false. `render_window` is called from
  those two places and nowhere else, both with the same `dropping`, so there is
  no path where it is true.

  **`_window.scss:124` styles `.window-joining` and has therefore been styling
  nothing.** Note D4's class audit is happy with this and rightly so: the class
  *is* written and it *does* have a rule. "Has a rule" and "can render" are
  different questions, and no scan of literals answers the second - the same
  lesson as `FROM_DEVICES`, arriving from the opposite direction.

  **Left as found, because the fix is a design call rather than a repair.** The
  test is named `a_titlebar_is_the_drop_region_and_the_body_is_not` and asserts
  the marker is not on the panel, which says the highlight is *meant* to be on
  the title of the window you would join. Dropping `&& tabs.is_none()` would
  make it appear - but that puts a highlight on screen during every tab drag,
  which nobody has seen and nobody asked for. **The user's call: light the
  titlebar, or delete the class and its rule.** Until then the count-zero
  assertions here are honest about the tree even though they cannot fail.

  **Why `CONFIG_CONTROL_PORT` and `CONFIG_FEEDBACK_PORT` are harder than they
  look**, checked 2026-09-03 so the next attempt does not start where this one
  did. They are `channel[data-test='config-controller-control']` and the
  feedback twin, and the `<Channel>` in `config.rs`'s `port_row` is drawn only
  when **both** the port exists *and* its joined-nodes list is non-empty
  (`config.rs:611`). Pressing *add control* makes the port but joins nothing to
  it, so the row stays a `<span>` and the count stays 0 - which is what
  `CONFIG_FEEDBACK_NONE`, the same `data-test` on a `span`, is for. The pair is
  well designed; it just means the positive case needs a MIDI device actually
  joined to the controller's port, not merely a port assigned. That is the
  `Session::KEYS` machinery `midi.rs` uses, so it is reachable - it is simply a
  new test rather than two lines added to an existing one.

  **`CONFIG_CONTROL_PORT` and `CONFIG_FEEDBACK_PORT` are done, 2026-09-03.** A
  new test, `routing::a_controllers_port_row_names_what_is_joined_to_it`, makes a
  controller, checks the row reads empty, pins the port in the matrix, wires a
  device to it with a `routing-link-cell` press, and asserts the row is now a
  `<channel>` - then does the same for the mouth after switching the motors on.
  **Both halves confirmed able to go red**: drop the wiring press and the
  assertion times out, which is the check that separates this from what was
  there before.

  **`RETIRED_REMOVE_ALL` and `RETIRED_ROW` are the last two, and they need a
  harness change rather than a test.** Traced 2026-09-03: the list comes from
  `tracks::retired::list`, which reads a `removed/` directory off the server's
  `Storage`, and the e2e server records into a fixed directory rather than a
  temporary one - so there is nowhere for a test to put a set-aside take. Making
  these positive means giving the harness a tracks directory of its own and a
  `Setup` flag that seeds one retired `.wav` and its note, the way `controllers`
  and `mapped` seed theirs. **That is D5's to arrange**, because D5 is changing
  what a retired take *is*, and a seed written against today's shape would be
  rewritten by it. Left alone deliberately, not overlooked.

## Decisions kept, so nobody re-litigates them

- **A press on something that cannot take focus raises no `blur`.** D18, closed
  2026-09-02, pruned from Group D on 2026-09-03 with the reasoning kept here.
  A range strip is focused as it is armed, so losing focus is the way out of the
  edit - but a press on an element that cannot hold focus moves no focus at all,
  and nothing disarms. `watch_outside` in `range_strip.rs` holds a document
  `pointerdown` listener while an edit is open, the way `control_menu.rs`
  already does, and tests containment with `Node::contains` on the strip's own
  `NodeRef` rather than with a selector.

  **Two things here cost an afternoon each and are worth not repeating.** The
  test's "press elsewhere" was not elsewhere: `PORT_STRIP` is the whole mixer
  strip and the range is drawn inside it, so WebDriver's centre-point click
  landed on the control being edited. It presses `PORT_NAME` now. And the
  `query_selector` half of `within` asks the wrong question - focusing an
  ancestor is leaving the strip, not staying in it - which is why the listener
  uses `Node::contains` instead.

- **The stylesheet now has a check, and reading SCSS by hand had missed eight
  live rules.** D4, closed 2026-09-03. `crates/web/src/classes.rs` is the class
  audit, built the way `l10n.rs`'s key audit already was: it reads the crate's
  own sources and stylesheets at test time and asserts that every class the
  markup writes statically resolves to a rule, a generated name list, or an
  allowance entry carrying a written reason. It runs as one `#[test]` in `web`.

  **The hand audit's fifteen were not the real fifteen.** Written down as a
  scanner, the first run named thirteen, and eight of those were the scanner
  being wrong rather than the markup. Two traps, both worth knowing before
  anybody writes another SCSS reader:

  - **A parent has to keep its leading dot.** Storing `.window` as `window` and
    then expanding `&-floating` against it yields `window-floating`, a bare word
    with no dot, which a scanner looking for `.name` never sees. That alone hid
    `window-floating`, `window-maximized`, `window-dock-drop-region`,
    `chip-dashed`, `form-range-input`, `form-range-value`, `meter-cover` and
    `rta-readout-idle` - every one of them properly styled.
  - **The braces of `#{...}` are not the braces of a rule.** A walk that counts
    `{` and `}` to track nesting tears
    `.window-drag-catcher.window-resizing-#{$edge}` in half at the `{` inside the
    interpolation, and both halves are nonsense. Interpolations are masked to a
    single character before the walk, and a `#{$var}` is then expanded against
    the keys of the maps its own file defines, which is what accounts for
    `window-resizing-south` and `window-resizing-west`.

  **So three classes were genuinely unaccounted for**, and the hand audit had
  all three right. `midi-devices` was deleted: it was its element's only class
  and `data-test="midi-devices"` sat beside it saying the same thing, which is
  the reconciliation the original item asked for. `form-actions` and `demo-band`
  are on the allowance list, because each is its element's only class and
  removing the name leaves the element with no identity at all. All three
  changes are rendering-neutral by construction, since nothing matched them.

  **The allowance list is the thing to watch.** It now holds two kinds of entry -
  a test hook, and an element's only class - and it is only useful while it stays
  short. Adding to it is the last resort, after a rule and after deletion.

  **The audit was blind to `then_some`, fixed 2026-09-03, and it found six more
  the moment it could see.** `written` read only the `classes!` arguments that
  were *whole* string literals, so `x.then_some("name")` - which is how nearly
  every conditional class in this tree is written - went unread. It now takes
  every string literal inside the invocation and lets `keep` throw out what
  cannot be a class name. **That is most of the conditional markup in `web`
  going from unchecked to checked**, and it is why the original run found
  fifteen rather than twenty-one.

  What it turned up, and how each went:

  - **Three were spare tokens beside a live class and are deleted**, which is
    the disposition D4 already used for its own nine: `endpoint` (beside
    `menu-offer`), `line` (beside `controller-meters`) and `unmetered` (beside
    `vertical`/`clickable`, and the sole class on a `<run-band>`, which is styled
    by element name). Nothing matched any of them, so all three are
    rendering-neutral.
  - **Two are test hooks and are allowed**: `open`, which `dsp.rs` counts as
    `.expander.open` at 0, 1 *and* 2, and `transfer-level`, which `dynamics.rs`
    reads and which `36a199a4` deliberately put back for that reason.
  - **`mistake` is allowed but is probably a defect.** `address_field.rs` writes
    it on an address that parses and names nothing - `Standing::Absent` - and no
    rule styles it, so the one state the field exists to mark is marked
    invisibly. It is the same shape as `.window-joining` under D9: a feature
    that never fires. **Not changed here**, because giving it a colour is a
    design call.

- **`crates/dsp` has no reachable panics, and its "38 sites" were never real.**
  A2c, closed 2026-09-02 with the user's permission to edit `dsp` in hand and
  **no code changed, because nothing needed changing**. `descriptor.rs` and
  `biquad.rs` contain **zero** `unwrap`/`expect`/`panic!`/`unreachable!`/`todo!`/
  `unimplemented!` in production code - verified twice, with the same scan
  `panic_ban.rs` itself uses.

  **The counts of 25 and 13 came from a naive scan.** Both files are dense with
  `&'static [ParamDesc]` signatures and static table literals that read as
  indexing to a pattern matcher. That is worth remembering the next time a count
  in this file is used to size a job.

  Two sites did look real and both resolved to proofs. `ParamDesc::choice`'s
  `names.len() - 1` is a private `const fn` evaluated at compile time, called
  from seven static table literals, all non-empty - an empty one is a compile
  error, and there is no runtime path through it. `eq::band`'s
  `index * BAND_STRIDE + field` can only overflow in a debug build at indices no
  caller supplies: all 34 call sites across `livemix` and `web` loop bounded by
  `MAX_BANDS` or pass a named constant, and a wrong index downstream reads as
  "no such parameter" anyway, since `PluginDescriptor::param` returns `Option`.

  `biquad.rs` has no integer division and no unclamped indexing: every division
  is on `f32`, `cascade` clamps its stage count to `out.len()` before slicing,
  and `process_block_pair` destructures a `&mut [Biquad; 2]`, which the compiler
  makes infallible.

  **The indexing line of work is now closed for `dsp` as well as the audio path.**
  `INPUT_SIDECHAIN < MAX_INPUTS` is pinned by a `const _: () = assert!` beside the
  two existing cross-crate asserts, so the one raw index that rests on it cannot
  go quiet.

- **The sends and feeds views are part of the mixer, and "Feeds" changed
  direction.** E1, delivered 2026-09-02 across six commits. *Sends* is now what a
  strip feeds; *Feeds* is what feeds it - so the word `Feeds` means the opposite
  of what it meant before, and any screenshot or note predating this reads
  backwards. `Flow::Sends`/`Flow::Receives` deliberately keep their names: the
  enum names a direction of audio flow, which does not change when a label does.

  A mixer is given over to routes **in place** rather than opening a window of
  its own, so two mixers can each be aimed somewhere different; the global
  `MixConfigs::sends`, `MixView::sends` and `sends_view` are gone rather than
  left beside the per-view mechanism. The bar across the top is permanent,
  hideable, and shows *"Showing sends for X"* with a clear - and it draws even
  when hidden and locked, because while a mixer is given over that bar is the
  only way out.

  **Three things the item got wrong, all the lead's:** it cited one line for the
  hiding when four places did it; it said "replace `editing ||` with a filter"
  without saying the default, so it shipped hiding by default - the opposite of
  the ask - and needed correcting to show-all; and it demanded a manual sweep
  that turned out unnecessary, since the help pages never name *Feeds* or *Fed
  by* as button text.

  **The e2e cost is the part worth remembering.** Eleven `mixer.rs` tests
  assumed the routes view opened a window of its own. One was deleted outright -
  its subject stopped existing - two were renamed because their *names* asserted
  removed behaviour, and five stale assertions rested on the old hiding. None of
  it was findable without running the browser suite.

- **A flex row does not need `flex-shrink: 0` to keep its height.** D3, settled
  2026-09-02 by measuring rather than reading. The lead argued the session
  picker's rows squashed because `min-width: 0` guards the wrong axis and no
  `flex-shrink` existed anywhere in `_context_menu.scss`. **All true, and it does
  not matter**: a flex item's automatic `min-height: auto` already floors it at
  its content height while `overflow` stays `visible`, and `menu-identity` sets
  neither. Computed styles on a real crowded row show every one of twelve holding
  26.68px at 1280x200, with the picker genuinely overflowing. **No CSS change was
  landed** - only the regression guard the item asked for, which proves the popup
  overflows before asserting the rows hold.

- **The DSP chart's corner labels cannot escape their chart, and do not.** D16,
  settled the same day. They are `position: absolute; right: ...` inside a
  `position: relative` wrap, so the mechanism that let a `.form-value` be cut does
  not apply. What looked clipped in a screenshot was the wrap sitting outside the
  visible panel - the body overflow D12 fixed. **The lead read this correctly from
  the source, then talked itself out of it by squinting at a screenshot**; the
  measurement restored the first answer. Two notes for whoever touches that test:
  the chart is not drawn at all in a dock as narrow as D12's check uses, and it
  needs the `timings` fixture, without which the check passes by finding nothing.

- **A mix view's row is written on a session change, not on every context
  update.** D17, fixed 2026-09-02. Joining a session with a mixer window already
  open left that session's windows menu empty for a real user: the window's key
  does not change across a join, so Yew keeps the component alive and
  `Mix::create`'s one call to `ensure` never runs again.

  **The obvious fix over-corrects and the reason is worth keeping.** Calling
  `ensure` on every `SetMixView` also fires when a mixer is *moved out* of a
  session, writing its row straight back. The race is real:
  `shared.send_to_session(..)` runs to completion before its own response is
  written, so the client sees the resulting `session_configs` broadcast while the
  departing window is still mounted and still in the old session. So the write is
  gated on the session id actually changing, which distinguishes a join from an
  in-session removal.

  **Two symptoms, one cause, and they looked unrelated**: `name_of` goes through
  `.get()`, which defaults a missing view to the empty name and renders "Mixer",
  while `listed()` returns only rows that exist. A correct title beside an empty
  menu is what a missing row looks like from the outside.

- **When a diagnostic says nothing, check the diagnostic before theorising about
  the silence.** D1, 2026-09-02: 17 help tests died on a wasm trap with no panic
  message. The chase spent a stack-size experiment, breadcrumb instrumentation,
  two wrong leads from the lead, and an authorised debug-symbol build. **The
  answer was in the stack trace the entire time**, behind a `.slice(0, 300)` in
  the diagnostic itself that cut it after two frames, in a build carrying Rust
  symbol names throughout. Widening it named the fault outright:
  `assert_hook_context` inside `Help`.

  The cause was `components/help.rs` registering two `use_effect_with` calls
  *below* an early return, so a render that returned early registered fewer hooks
  than one that did not. The X button survived it and Done did not, because Done
  writes a config and gets three consecutive re-renders where the X gets one.

  **Two corollaries worth keeping.** Hoisting hooks is not enough on its own -
  the first attempt added them above the return and left the originals below,
  giving four effects and a failure identical to the bug, which would have read
  as "the diagnosis was wrong". And **C1's panic ban could never have caught
  this**: the panic is inside Yew, and the ban scans our own source for panicking
  calls. That is a precise limit on what it guarantees.

  The same lesson was applied within the hour: `wait_texts` reported what it
  expected and never what it read, so an empty list and a wrong name failed
  identically. It now says `last read [...]`, and that immediately settled D17.

- **A split's visibility cost is not always recoverable, and B4 is the case that
  proves it.** B1 widened ten items and put nine back once their callers moved
  into the same file; B4 widened **44** and put back **zero**. That is not
  carelessness - it is what the two files are. `impl Component for Tracks` never
  moved, and the four seams call each other constantly: `lane` needs `take_menu`
  and three transport methods to draw one row, `takes` needs five waveform
  methods, `transport` needs two more. **The seams are independent of the
  component, not of each other.** So the widening is the real price of the split,
  and the honest report is the one that says so rather than finding a number to
  put back.

  Ask the question both times anyway. The answer differing is the information.

- **A value clipping in a narrow panel was a missing wrap, not the type scale.**
  D12, fixed 2026-09-02 by `overflow-wrap: break-word` on the shared
  `.form-value` rule. Written down because the wrong diagnosis is the tempting
  one and the lead reached for it first: the reading was set at `$text-xl` and
  looked like a ratio compounding against its container. **It is not, and the
  proof is that the plain `.form-value` beside it - no size override, 18px -
  overflows in exactly the same way.** A size cannot explain a failure that
  happens at every size. What was missing was permission to break a word, and it
  was missing everywhere `.form-value` is used, which is why the fix belongs on
  the shared rule rather than in the DSP panel.

  The general lesson is worth more than the line: **before blaming a value for
  being too large, check whether the smallest instance fails too.**

- **How `shared.rs` was split, and what deliberately stayed.** B1, landed
  2026-09-02 in two commits (`e5da8652`, `1825cdab`). **7475 lines to 2705.** The
  entity types and then all 209 `impl SharedState<'a>` methods moved into
  `shared/shared/state/{ports,buses,dcas,tracks,plugins,sessions,solo}.rs`.

  **What stayed in `shared.rs` is the point of the record**, since the obvious
  next question is why it is still 2705 lines: notify, config and session
  sequencing; MIDI, peer and monitor; timings and health; graph rate, quantum and
  clock; the PipeWire graph-link, node and port bookkeeping; the generic
  `ControlTarget`-driven `update_state`; and `desktop_controls`, which reads
  across every entity. The PipeWire bookkeeping is **deliberately not filed under
  `Port`** - it is routing at the device-graph level, a different abstraction from
  the mixer's own `Port` and `Bus`, and filing it by name would be a lie about
  what it is.

  Two placements that could reasonably have gone the other way: `drop_chain` sits
  in `plugins.rs` because that is what it operates on, not with either of the port
  and bus removals that call it; and the `transport`/`exchange`/
  `tracks_directory`/`track_files`/`set_storage` accessors stayed together in
  `tracks.rs` rather than splitting `set_storage` out for sounding more generic
  than its neighbours - cohesion beat purity.

  **The visibility debt the split took on was paid back, not just noted.** Commit
  1 bumped ten items from private to `pub(crate)` because the still-unified impl
  block reached across the new boundary. Commit 2 moved those callers, so nine of
  the ten went back to bare-private. Five new bumps were genuinely needed. **Net
  widening: seven items, not sixteen.** A split that quietly leaves a crate more
  exposed than it found it has given something up; this one gave up very little,
  and only because somebody went back and checked.

- **`expect` over `allow` for a dead-code allowance, except where tests use the
  item.** Settled 2026-09-02 doing D7. `expect` goes red once the allowance stops
  being needed; `allow` sits there for ever after the thing it excused has gone.
  **The exception is an item used only by its own tests**: the lint fires in a
  normal build and not in a test build, so `expect` is unfulfilled under
  `cargo test` and warns. `set_smoothing_nanos` in `gain_smoother.rs` is that
  case and keeps `allow` with a reason.

  **D14 was the same shape and came out the other way**, which is why both are
  here: three `audio::control` fader tests failed, and tracing the arithmetic
  showed each had been *correctly* calibrated to the old 1000-wide fader table.
  The tests were right when written; `FADER_MAX` moved to 1200 under them. So a
  failing assertion is not evidence the assertion is wrong - work out what the
  code now yields and why before touching either side. One of the three was a
  literal `999` meaning "one step off the top", true only while the table was
  1000 wide; it now reads `api::fader::FADER_MAX - 1` and cannot go stale again.

  D7 itself proved the point. It listed three items as having no caller; **two
  did** - `Error::new` has five production callers and `Source::JsValue` is built
  by its own `From` impl. Both allowances were stale, and had they been `expect`
  they would have gone red the day they stopped being true instead of being
  copied forward into an item as fact. What is genuinely unread on `JsValue` is
  the payload, kept for the `Debug` rendering.

- **`web/src/components/eq.rs`'s `.expect` is provably unreachable, and stays.**
  Settled 2026-09-02, having been filed as a live defect and then disproved.
  Worker 1 raised it during A1 as the one genuine residual: `eq::param` unwraps
  the `Option` from `descriptor(PluginKind::Eq).param(index)`, and a band index
  outliving a reconfiguration looked like it would return `None`. **It cannot.**
  Three separate bounds hold it, and all three were checked against the tree:
  `eq::bands` is `(count.max(0) as usize).min(MAX_BANDS)` (`dsp/descriptor.rs:541`)
  so a corrupted stored count cannot exceed 16; `Plugins::section_of`
  (`web/components/plugins.rs:699`) clamps a stale `Section::Band` back to
  `HighPass` the moment it no longer fits; and the table is sized
  `PARAMS = BAND_BASE + MAX_BANDS * BAND_STRIDE` (`dsp/descriptor.rs:552`), so
  every index a bounded band can produce names a parameter. `AddBand` and
  `remove_band` each carry their own guard on top of that.

  It now carries a proof comment and sits on C1's allow-list with that reason,
  which is the right resting place: a panicking line that stands with a written
  proof rather than silently. **Do not re-file it** without new evidence - a
  fourth bound going missing, or a caller that reaches `eq::param` without one.

  The wider lesson is why this is written down at all: **two workers disagreed
  about reachability and the one with the item's authority was wrong.** Worker 1
  had written the A1 sweep and was reporting from that context; worker 2 traced
  the bounds. Trace it, do not defer to whoever touched it last.

- **The mappings window's filter stays unstored.** *(2026-08-31)* It lasts as
  long as the window does. A longer life means giving `WindowKind::Midi` a
  payload, and a window's kind is its *identity*, so a filtered and an unfiltered
  mappings window would be two windows rather than one showing something
  different. What it would buy also got cheaper: narrowing to a controller is one
  press from three windows now (`90134a0a`), so a window reopening narrowed to
  whatever was read an hour ago would be more surprising than useful. **The
  comment in `state.rs` should lose its "see TODO.md"** - this is the answer.
- **Stored setups are dropped, not migrated.** Versions bump and old rows read as
  nothing. This is the third time it has cost the user their mappings; it is
  their decision, recorded so nobody softens it later by accident.
- **Retire the pre-keyed database test along with the vintage it describes**, and
  do it **explicitly**, in a commit that says what went and why. A silent
  deletion of the only thing asserting an older database survives the move to
  keyed tables is the erosion this file exists to catch.
- **Omit and force off**, for a controller-connected output port. It already
  stands on the `To` axis with every crossing into it voided, so that column of
  pure voids is drawn either way. `reaches` *calls* `Crossing::of` rather than
  copying it, so changing the answer later costs nothing. **Gap declared, not
  filled:** no browser test covers the disabled switch.
- **Group the signal filter with the devices switch and hide it with them.** Cost
  known and accepted: on a desk with nothing plugged in, the filter is
  unreachable.
- **A routing crossing held by a rule wider than itself cannot be moved by a
  mapping.** Deliberate, stated in the code, and in `AGENTS.md` - the matrix opens
  the rules window there and a mapping has no window to open.
- **A crash during boot reports nothing but a timeout** (`e2e/src/lib.rs`). An
  application that dies while being restored takes the watcher with it. The
  comment recording that this cost an afternoon of bisecting is kept, because the
  hazard is not gone: the most explanation-worthy failure still has the least to
  say.

## Operational - the user's to settle

- ~~**An unaccounted worktree, `context-menu-rework`.**~~ **Resolved 2026-09-02:
  it is gone.** Neither `git worktree list` nor `git branch` knows the name any
  more, and the item recorded it as having no commits ahead and only
  generated-file diffs, so nothing was lost with it. Nothing to do.

- **Three of the user's own branches carry unmerged work, and none is on this
  list.** Found 2026-09-02 while checking the above. All authored by the user,
  none merged, and each has real commits rather than stray diffs:

  | branch | ahead | what |
  |---|---|---|
  | `worktree-cut-tool` | 2 | *Cut takes with a razor rather than only at the playhead*, *Let the razor cut from the ruler too* |
  | `worktree-routing-tweaks` | 2 | *Say what a line carries, and reach a rule from the line it holds*, *Stand a turned line's press at the foot of its band* |
  | ~~`help-watch-midi`~~ | - | **Merged and deleted 2026-09-03**; its one commit was already on main as `52a61d56` |

  Last touched three to four days ago. **This is the user's to settle, not a
  worker's**: whether each is finished and wants merging, abandoned, or still
  in progress.

  **Checked again 2026-09-03, and only `worktree-routing-tweaks` is still a
  live question.** `help-watch-midi` is gone with the worktrees. `worktree-cut-tool`
  is settled below as superseded and wants deleting rather than merging. Both
  survivors read **2 ahead, 207 behind**, so whatever is done with them is a
  replay onto a tree that has moved a long way, not a merge.

  **All three already conflict with `main`, and it is not the day's merges that
  did it** - checked both ways, they conflicted against `690d9f00` before any of
  today's work landed. But two of them are getting harder by the hour, which is
  the reason this is worth reading now rather than later:

  - **`help-watch-midi` is the cheap one and is not really a conflict.** Its only
    clash is `crates/web/assets/help/40-midi.md`, which `11b1f6cf` ("Rewrite the
    manual to be less ass", 2026-09-01) **renamed** to `60-midi.md` - the 40 slot
    is now `40-effects.md`. So the branch's one commit, *Say how to watch a
    channel's MIDI traffic*, wants replaying onto the new filename. Its content
    is probably still wanted; nothing about it has been superseded.
  - ~~**`worktree-cut-tool`**~~ **- superseded, abandon it. Settled with the user
    2026-09-02.** Its two commits are dated **29 August**; main's razor arrived
    **30 August** as `c9c8e5ed`, *"Show where the razor would cut while it is
    being aimed"*, and was already in the tree at this session's first commit.
    Main's version is the later, more developed one - it previews the cut while
    aiming, which the branch predates. The branch is the earlier draft of work
    that was subsequently finished and landed.

    **The lead's rescue map for it was wasted effort built on a misreading**, and
    the mistake is worth naming: `git diff main...branch` (three dots) shows what
    happened *on the branch since it diverged*, so the razor read as something the
    branch **added**. Both sides had it. `git diff main..branch` (two dots) would
    have shown that at once. **Three-dot answers "what happened here", not "what
    would this bring".**

  - **The conflict analysis and hunk map for `worktree-cut-tool` are gone with
    it.** They were written when the branch looked like unmerged work that needed
    replaying across B4's split; it turned out to be a superseded draft, so
    mapping its sixteen hunks was effort spent on a question that had already
    been answered by the tree. Kept only as the note above, and as the reason to
    check two-dot before three-dot next time.

  - **`worktree-routing-tweaks` conflicts in `routing.rs` and `en-US.ftl`**,
    which are E1's two main surfaces - and `en-US.ftl` is a single-writer file.

    **Read 2026-09-02, and this is less alarming than it first looked.** The
    branch's `en-US.ftl` work is about *rules*: it adds `toolbar-rules`,
    `window-rules-device`, `routing-line-rules`, `routing-line-rules-device`, and
    removes the four `routing-empty*` strings and `graph-carried`. **None of those
    is a key E1 touches** - E1 rewrites `mix-group-sends`/`mix-group-receives`
    and the `strip-sends`/`strip-receives` names. So the collision is positional
    rather than semantic: two writers in one file, not two edits to one string.

    Its `routing.rs` work is likewise in `probes`, `Line`, and the `Component for
    Routing` impl, whereas **E1 mostly reads `routing.rs` rather than writing
    it** - E1f copies `filter_bar`'s shape into the mixer's own bar, and its
    writes are in `mix.rs` and `mix_view.rs`. So the earlier warning here
    overstated the overlap: these two can very likely proceed in either order,
    provided only one of them is in `en-US.ftl` at a time, which is the rule for
    that file anyway.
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
  surface and to nothing on the audio side, which is the separate driver group it
  needs. The other half is a reading of a running system: which group
  `Midi-Bridge` is actually in, and the fact that this machine has
  `clock.force-quantum` set to 64 - which makes the per-node override inert, so
  the control would quietly do nothing.
- **The measurement, owed to the user.** Two machines carrying MIDI over a link
  on a real network, long enough that the drift is a number rather than a guess:
  how far apart the two clocks are after an hour, and what the fast path loses on
  that network. Everything needed is in the code and documented; nothing in this
  repository can take it - it wants two machines and an hour.

## Not a work item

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
