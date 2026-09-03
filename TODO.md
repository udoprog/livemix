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

- **`RetiredReason` is a one-variant enum whose job `RetiredPass` is already
  doing.** Found while working D5's second slice. Its doc says "every way a take
  can be retired is a variant here, so the ways it can happen are a list somebody
  can read", and the only variant is `Unnamed`; all three `retire` call sites
  pass it. The reason is also *derivable* from the pass at every one of them -
  `Startup` and `AfterRecording` both mean "a sweep found a file nothing names",
  `Forgotten` means "the undo step that named it went" - so inventing variants
  now would write the same fact in two places, which is the thing A6 is an item
  about. Either give it variants that say something the pass does not, or take it
  off the wire; do not fill it in for the sake of the doc.

- ~~**`Block` builds a keydown callback per block per render.**~~ **Done
  2026-09-03**, in the order the note asked for: a test first
  (`mixer::a_block_is_pressed_by_the_keyboard`, checked against a `Block` with
  its handler taken off, where it times out), then the change. `ui::press` is one
  callback for the whole page now - a `thread_local` it clones - so every
  pressable block shares it instead of minting an `Rc` a render, and `Block` uses
  it in place of the closure that synthesized a `MouseEvent` at its own
  `onclick`. **The test's own lesson is worth more than the change**: it left the
  transport rolling and turned an unrelated mixer test red in the full run while
  passing on its own. A test that changes the desk puts it back.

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
| **2. Tests that cannot fail** | ~~**D8**~~, ~~**D9**~~ both landed | ~~**C4**~~, ~~**C3**~~ landed |
| **3. Enforce, and stop re-rendering** | ~~**A4**~~ done and pruned | ~~**C1**~~ landed |
| **4. Stylesheet integrity, and the big split** | ~~**D4**~~, ~~**C2**~~ both landed | ~~**B1**~~ landed |
| **5. Frame cost, and one seam** | **A3** *(`meter.rs` done, rest open)* | ~~**B5**~~ landed; **D2** |
| **6. The rest** | ~~**B3**~~, ~~**B4**~~, ~~**B2**~~ all done and pruned | ~~**D7**~~, ~~**D3**~~, ~~**D1**~~ all landed |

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

**Green again after the day's A3, A6 and D5 work, 2026-09-03: `cargo test -p
e2e` is 271 passed, 0 failed**, and `cargo test --workspace --exclude cli
--exclude e2e` is clean. That covers a lot of moved browser code - the tracks
window's presses, the plugin editor coming off the meter frame, the transport
bar - and the three tests added along the way.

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

  **Re-scoped 2026-09-03, and the correction above is itself wrong: ports
  already have a stored row.** The premise it rests on - that ports are runtime
  state nothing writes down - does not survive a look at the schema:

  - `migrations/0000-00-00-00-initial.sql` declares `CREATE TABLE ports (id
    INTEGER PRIMARY KEY, direction, signal)`, with `port_config` beside it for
    every keyed field. `db.rs`'s `port_ops` writes both for **every** port in
    shared state, with nothing filtering `Signal::Midi` out, and `select_ports`
    reads them all back.
  - `Shared::from_config` builds the ports map straight from `config.ports`,
    and it runs in `Application::run` **before** the controller loop that the
    correction was written about. So by the time that loop runs, the control
    port has already been restored under its own id.

  **So the gating question's answer is "no" after all**, and A6 is the item it
  originally was: move the reference onto the port, drop `control`/`mouth`, and
  `set_controller_config` collapses with them.

  **And the boot loop is not merely redundant.** `add_port_with_id` builds a
  *fresh* `Port` and `insert`s it over whatever key it is given, so for each
  controller port it discards what the database just restored - name, order,
  kind, channel - and re-notifies every `ConfigField::PORT`, which writes the
  defaults back. What comes back is only what something else derives:
  `reconcile_controller_ports` re-names and re-colours a controller's ports
  from the controller, so the name and the style return; the stored **order**
  does not. That is the shape of the whole item in one place - the same fact
  kept twice, and the copy winning over the original.

  **Tried on the same day, and the run corrected the reading: the boot loop
  stays.** Deleting it turned 13 of the 32 `midi::` e2e tests red at once.
  `Application::with_controllers` has **exactly one caller in the tree - the e2e
  harness** - and the controllers it hands in name fixed port ids (`KEYS`,
  `PADS`, `SURFACE`) that were never in a running desk and so are in no `ports`
  row. The loop is what brings those into existence, and the seeded MIDI traffic
  is addressed to them. So the loop is **the harness's port seeding**, not a
  restore: a desk's own controllers come back from the database with their ports
  and never reach it, because `main.rs` never calls `with_controllers` at all.
  Said on the method now, since nothing at the call site suggests it makes ports.

  **What that leaves of the correction above.** Its conclusion was right and its
  reason was wrong. Something does need a controller's port identity before the
  port exists - but it is a *supplied* controller, not a restored one, and the
  cost is not "give ports persistence" because ports already have it. **A6 is
  the item it was originally written as.**

  **Attempted 2026-09-03, and stopped on a blocker neither the item nor either
  correction saw: a port may be read by more than one controller.** That is not
  an accident of the code; it is written down and tested.
  `shared/monitor.rs`'s `a_port_two_controllers_read_is_written_down_twice` says
  it in its own words - *"A port may be joined to as many controllers as somebody
  gives it and each reads what crosses it its own way, so a message is written
  down once for each - and a line written against the port could not have said
  which of them read it."* That sentence is the reason the MIDI log's subject is
  the controller rather than the port, and `controllers_of` returns a `Vec` for
  the same reason.

  **So `controller: Option<ControllerId>` on the port cannot hold the model.**
  The reversal needs either a list on the port or a join of its own, and both are
  a different item from the one written here. **This is the question to put to
  the user before anybody writes code**: is many-controllers-to-one-port a
  capability livemix keeps, or is it a property of the model that nothing but a
  test has ever used? Nothing in the product reaches it - a controller's ports
  are minted for it by `reconcile_controller_ports`, and
  `set_controller_config` stops a browser from naming a port at all - so it may
  well be free to give up. But it is the user's to give up, and the monitor's
  design leans on it.

  **How far the attempt got, and why none of it was kept.** A port carrying its
  own `controller` was plumbed end to end - `PortUpdatedEvent`, `shared::Port`,
  `config::Port`, the browser's mirror, and a `port_config` key, which needs no
  migration because the `ports` table keeps its three columns. Then
  `controllers_of` and `owned_ports` were moved onto it, which turned the eleven
  `shared::monitor` tests red and surfaced the blocker. **The whole of it was
  reverted rather than left in**: a port that carries a copy of the fact with
  nothing reading it is the same fact in two places, which is the defect this
  item exists to remove. What the attempt is worth is written here instead.

  **Two things for whoever takes it, once that question is answered:**

  1. **Reverse the reference**: `controller: Option<ControllerId>` on the port,
     `control`/`mouth` go, `controllers_of` becomes a field read,
     `set_controller_config` collapses, and
     `a_stale_row_cannot_take_a_controllers_ports_away` stops guarding a bug
     that can be expressed. The stored side is a column or a keyed field on
     `ports`, which already exists - not a new table. It is still a schema
     change under the standing decision that stored setups are dropped rather
     than migrated, so it lands as a version bump.
  2. **Give the harness a way to seed a controller's ports**, because that is
     what `with_controllers` is really for and the reversed model has to keep
     doing it. `add_port_with_id` is `pub(crate)`, so the seeding has to stay
     inside `Application`; what changes is that it writes the port's
     `controller` rather than the controller's `control`.

  **One thing landed from this pass**, in `shared/midi.rs`:
  `a_stored_controller_port_survives_a_restart` builds a `Config` holding a MIDI
  port at order 17 and a controller naming it, and asserts that `from_config`
  plus `reconcile_controller_ports` keeps that id, that order, and mints nothing.
  It is the property step 1 has to preserve. Checked against
  `add_port_with_id` standing in for the boot loop, where the order comes back
  **6** instead of 17 - which is also the demonstration that the loop clobbers a
  restored port, should it ever be pointed at one.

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

  **`tracks/takes.rs`'s title is held now, 2026-09-03.** A take's tooltip is the
  `l10n.msg` this item warns about: one Fluent format, two `timecode`s and a name
  clone, per take, per frame, saying the same sentence until the take moves. It
  is a `TakeTitle` in a `RefCell<HashMap<SnippetId, _>>` on the component now,
  held beside the things it was built from - the take's place and length, the
  graph's rate, the lane's name, and the width mismatch where there is one - so a
  frame that moves none of them is a lookup and a pointer clone.

  **The key is the inputs rather than a message to drop on**, and that is the
  part worth keeping: `Msg::Changed` carries the transport, so it arrives at
  nearly frame rate, and clearing on it would have thrown the cache away about as
  often as it was filled. Language is the one input not in the key and
  `Msg::SetL10n` clears the map; entries are retained against the live snippets
  beside `peaks` and `drawn` on `Msg::Changed`.

  **Guarded by `tracks::a_takes_reading_follows_what_it_reads`**, which pulls a
  take's end in and waits for its reading to follow. Checked against a cache
  deliberately blinded to length, where it fails - so it can tell the two apart
  rather than passing because nothing looks. `cargo test -p e2e -- tracks::` is
  22 passed, 0 failed.

  **What is left in that file is not on the frame.** Its counted `to_string`s are
  mostly in `take_menu` and `prompts`, and both draw only while a menu or a
  prompt is open - one at a time, on a press. What `take` still allocates every
  frame is the two `format!`s for the take's own box and each part's, and those
  vary with zoom and scroll rather than with the frame. **`plugins.rs` is next in
  frame-rate order.**

  **`plugins.rs` came off the frame entirely, 2026-09-03, which is better than
  amortizing it.** The editor was redrawing on every `Msg::SetSamples` - so every
  parameter row of the open plugin, its callbacks and its address strings, sixty
  times a second - and the only thing on that window which moves on the frame is
  the dynamics transfer curve. The levels now reach the curve directly:
  `LiveTransfer` takes `GlobalSamples` from context and reads the plugin's levels
  itself, where before they were handed down from `Plugins::editor`. `SetSamples`
  redraws the editor only when the graph's **sample rate** has moved, which is
  what the EQ curve is drawn against and is the one other thing the samples
  context carries for this window.

  **So the counted allocations in that file were never the item.** They are still
  there and they are now paid when a parameter changes, which is a press - the
  rate they were being paid at was the whole defect. **Where a window redraws for
  one moving dot, move the dot, not the strings.**

  Guarded by what was already there: `dynamics::` asserts the plot and its run of
  meters are drawn, which is exactly what a context the subtree does not carry
  would take away. `dynamics:: eq:: dsp::` is 12 passed, 0 failed, and
  `cargo test -p web` 251.

  **The transport bar builds its presses once, 2026-09-03.** It redraws on the
  meter frame - `Msg::Frame` returns true unless the clock is being typed in -
  and it was making six `Callback`s in `view`, so every block's props were
  unequal to the last frame's and the whole row redrew to move a clock. They are
  a `Presses` struct built in `create` now, which is the `strip::Presses` pattern
  `AGENTS.md` already names.

  The clock's own press carried a `String`: it captured `timecode(seconds)` at
  render so the field could open holding it. It is `Msg::EditHere` now and the
  reading is worked out when the press lands - the same string, one fewer
  allocation a frame, and the press carries what it is *on* rather than what it
  would set. Guarded by `mixer::the_readout_opens_holding_what_it_read`.

  **`Block::render` said "true" with a `to_string`**, on `aria-pressed` and
  `data-learning`, which every block on the desk paid. Both use `ui::said` now.
  That helper existed twice - `ui::pressable::said` and a private one in
  `meter.rs` written for A3's first slice - and `meter.rs` uses the shared one
  now.

  **The lane head holds its presses too, 2026-09-03**, which is the same fix as
  the transport bar's and a larger one: a head was building **twenty-three**
  callbacks per lane per frame - the three blocks, the gain knob, the four name
  handlers, the aim, the menu, the source picker, five for carrying a lane, and
  two runs of four for the two grips. They are a `LanePresses` built the first
  time a lane is drawn and kept in a `RefCell<HashMap<TrackId, Rc<_>>>` until the
  lane goes, pruned beside `peaks` and `titles`.

  **The wheel is now built once as well**, and that took a small model change:
  it captured `self.span` to turn a sideways turn into seconds, so it could not
  outlive a zoom. It carries `Msg::PanAcross(fraction)` instead and the view
  multiplies by its own span when the press arrives - the same shape as the
  clock's `EditHere`, and the same reason. **A callback that captures a value
  cannot be held; one that carries a question can.**

  Guarded by `tracks::panning_the_timeline_moves_it_by_what_the_wheel_gave`,
  which turns the wheel 100px across and asserts the take moves 100px - the
  span cancels, so the assertion holds at any zoom and fails loudly if the
  fraction is not scaled (10px against 100px when the multiply is dropped, which
  was checked). `e2e` gained `wheel_across`, there being no way to turn a wheel
  sideways before. `cargo test -p e2e -- tracks::` is 23 passed, 0 failed.

  **And a take holds its four presses, 2026-09-03.** The body, the menu and the
  two edges were four callbacks per take per frame; they are a `TakePresses`
  keyed by `SnippetId` now. Two details worth keeping:

  - **What the press does depends on the tool**, so the map is dropped in
    `Msg::SetTool` rather than keyed on it - a tool change is a press, not a
    frame, and a stale entry here would cut a take that was meant to be picked
    up. The suite already walks exactly that path:
    `the_cut_tool_splits_a_take_and_leaves_the_playhead_in_the_cut` cuts, returns
    to the hand, presses a take and asserts it is *selected* and that there are
    still three takes.
  - **`draggable` came off the wire.** It was `!recording` computed at render and
    carried in `Msg::PressTake`; the view has to look the take up to draw it
    anyway, and so does `update`, so the press stopped carrying an answer it was
    not the one to give.

  **What is left in that family is below the bar without a profile**, which the
  item asks for before the varying half: the per-take and per-part `format!`s for
  the boxes (they vary with zoom, scroll and drag rather than with the frame),
  and the crossing and fade-handle callbacks in `tracks/waveform.rs`, which are
  per crossing and there are usually none.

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

### Group C - guards, so the next one is caught rather than read

Three of the defects found this year were dead CSS or dead selectors, found by
reading rather than by any gate. `AGENTS.md`'s *Nothing gates what a stylesheet
means* is the standing note; these are the two things that would change it.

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

  **Second slice landed 2026-09-03: three ways the audit's guarantee leaked,
  all of them the same question answered three times.** *Who still names this
  recording?* was being asked once by the sweep, once by the eviction, and once
  by nobody:

  - **`History::recordings` named only a snippet's first part.** A crossfaded
    take is one snippet of several parts, each with a recording of its own, and
    `recording_id()` answers for the first of them. So the sweep, which uses this
    to decide what the history could still bring back, thought the audio under a
    fade was unreferenced. Same in `RestoreTrack`, for every snippet on the
    track. Guarded by `a_joined_take_names_the_recordings_under_all_of_its_parts`.
  - **A step falling off the depth asked whether a *track* still played the
    recording, and never asked the rest of the history.** Two takes can play one
    recording, so removing both put two steps in the history naming it; the first
    to fall off retired audio the second could still restore. Guarded by
    `a_recording_a_later_step_still_names_is_kept`, which evicts them one at a
    time and asserts the file survives the first and goes with the second.
  - **`remember` threw away the steps ahead of the cursor without reporting
    them.** Doing something new after an undo truncates the redo branch, which
    kills steps exactly as the depth does, and only one of the two paths
    reported. It reports both now. **In practice this is symmetry rather than a
    live leak** - an undone removal has put its take back on the desk, so the
    audio a discarded step names is being played - which is what
    `a_step_thrown_away_keeps_what_is_back_on_the_desk` pins down, since a
    careless version of this fix would retire it.

  Note the second fix depends on the first: the "still named" set comes from
  `History::recordings`, so an under-reporting walker would have made the new
  check quietly wrong in exactly the crossfade case. All three checked against
  the code they fix - each test fails with its own fix reverted. `cargo test -p
  livemix` is 613 passed, 0 failed.

  **Third slice, and the one the decision actually asked for: a set-aside take
  can be put back, 2026-09-03.** The chosen shape was argued for on the grounds
  that a list of its own "gives somewhere to browse and restore from, which
  neither of the other shapes does" - and only browsing and removing had been
  built, so the list was a record of what went rather than a way back. There is a
  `RestoreRetiredTake` request now, a press on each row, and
  `retired::take_back`.

  **What a restore does, and why.** It reads the audio, takes the set-aside copy
  and its note away, writes the audio afresh under a new name, and places it on a
  **lane of its own** at zero. Three choices worth naming: the audio is rewritten
  rather than moved, so a restore that fails part way cannot leave the same
  recording in the list and on a lane at once; a new lane means no take is ever
  landed on top of another, and the person can move it where it belongs; and the
  restored take is an ordinary take, so ordinary removal and undo apply to it
  with nothing special about where it came from.

  **The fixture was lying.** A `retired` e2e run seeded its set-aside take as 64
  zero bytes, which is not a readable WAV - fine for a list that only ever
  counted rows, useless the moment anything reads one. It is a real recording
  now, built by the same writer `write_wav` uses. Guarded by
  `settings::a_set_aside_take_is_put_back_onto_a_lane` (checked against a handler
  that does everything but place the take, where it times out) and by
  `retired::a_take_taken_back_leaves_the_list`, which also pins that the same
  take cannot be taken back twice, and by
  `a_take_taken_back_cannot_name_a_path`.

  **What is left of D5 is the judgement, not the code.** Every path into the list
  is covered, the list is undo-independent, and it now has both ways out - back
  onto a lane, or off the disk. `RetiredReason` is still a single `Unnamed`
  variant, and see *New tasks* for why filling it in is not obviously right.

  ~~`20260829T210128-5Pu2SG0o-z8.*` is deliberately left in `removed/`.~~
  **Deleted 2026-09-02 on the user's instruction** - unreferenced, and the
  startup pass would only set it aside again. The other recording in `removed/`
  (`20260829T210118-Y3aaN85oOhc.*`) is untouched.

## Decisions kept, so nobody re-litigates them

- **Where a `>` is right and where it is a trap.** C2, finished 2026-09-03.
  `crates/web/style` went from 140 child selectors to 116, and the twenty-seven
  that reached a shared glyph - `> .icon`, `> .tap` - are all gone.

  **The distinction the item did not have.** A `>` is fine when the container is
  laying out its own direct children (`.segmented > .btn`, `row > block:not(:last-child)`,
  `strip > readouts`) or when a component styles its own anatomy
  (`line-meter > .cover`). It is a trap when it reaches a **leaf that can be
  wrapped** - a glyph - because the day somebody nests it one deeper the rule
  stops matching and nothing goes red. Of the original 140, only the glyphs were
  that; 19 are positional and cannot be classes at all, 3 are universal slots,
  and the rest are anatomy or slots.

  **`_glyphs.scss` is the answer and it already existed.** It is used after
  `_icons.scss` and `_taps.scss` precisely so a one-class glyph rule wins on
  source order, and its own comment says so. Every converted rule is a named
  class there, written on the glyph where it is rendered. **Read that file
  before inventing a mechanism.**

  **Three things that bite, all recorded in `AGENTS.md`:**

  - **A scoped rule moved to a bare class loses the cascade.** `.meter` and
    `.chain-power` are declared in `_mix.scss`, imported later, at equal
    specificity - so a bare replacement class silently lost, twice, through a
    green 267/0 run. Compound it (`.meter.run-meter-column`) or put it in
    `_glyphs.scss`.
  - **`--icon-color` cannot be inherited from a parent**, because `.icon`
    declares it on itself. Anything keyed on a parent *state* therefore has to
    name the glyph class: `block.link.active .block-glyph`.
  - **A shared child wanted at three sizes takes a custom property**, not three
    classes. `tap_glyph` reads `--body-tap`; two containers set it.

  **And a selector nobody could have seen failing**: `.form-label > .icon`
  matched nothing at all, because the only icon near a form label is the `Help`
  glyph and that sits inside `.form-help`. Deleted. Ask whether a rule can match
  before converting it - the same question that found the five under D9.

- **What a count-zero assertion is worth, and the five things it hid.** D9,
  finished 2026-09-03. Twenty-six selectors were only ever asserted at zero;
  every one now has a positive counterpart, is paired with one on a neighbouring
  selector, or is `TRAFFIC_ADD`, which has no positive case by design and says so.

  **It was written expecting one defect and found five.** `ERRORS` (fixed as
  D8), `GATE_ROW` (a class selector cannot match `plugin-param-gate`, so the
  test wanted `[data-test='plugin-gate']`), `CONTROL_MAPPINGS` (the `data-test`
  never existed - the string was only an l10n key), and two that render nothing
  at all and are therefore open decisions rather than repairs:
  `.window-joining` and `mistake`.

  **Three ways an audit of this lies to you, each of which cost a round:**

  - **Containing a string is not being able to render it.** `FROM_DEVICES` and
    `TO_DEVICES` are emitted by a match arm whose only caller filters
    `RoutingKind::Devices` out. A `data-test` audit that asks "does this literal
    appear" cannot see an unreachable path.
  - **A message key and a `data-test` are spelled alike.** That is how
    `CONTROL_MAPPINGS` survived a reading pass.
  - **A mechanical audit cannot see a pairing written on a neighbouring
    selector.** Four of the eleven "zero-only" names are honest absence checks
    whose positive half is asserted three lines away on a different selector.
    That is the one thing a script gets wrong and a reader gets right.

  **And a state a test cannot reach can be seeded.** The retired-takes rows
  needed a set-aside take, which follows recording and so cannot be made through
  the browser. `livemix::testing::seeded` writes to the in-memory take storage
  before the desk reads it - the general answer whenever a browser test needs a
  state the browser cannot produce.

- **How `window.rs` was split, and what deliberately stayed.** B2, finished
  2026-09-03 across five commits: the routing vocabulary, the stored-layout
  encoding, the drag/resize/dock geometry, the fourteen layout-persistence
  methods, and finally the twelve rendering methods as `window/render.rs`.
  `mod.rs` went 7122 -> 4012.

  **What stayed is the point.** The window *identity* group - `find`,
  `find_or_create`, `ui`, `kind`, `window_key` - is what `impl Component`
  reaches for constantly, so moving it buys a smaller file and costs a hop on
  every lookup. What is left in `mod.rs` is that group, the `Component` impl and
  about 1090 lines of tests, and none of those is a cluster that lifts out.

  **The technique that made it cheap**: sort the methods by what each is *about*
  before opening the file, then diff the names you find against the sort. That
  turned B4 from two commits into one and B2's last pass into a single block
  move of 968 lines with no other change. Five of the twelve needed
  `pub(super)`; the other seven were already private to the group, which is a
  fair sign the cut was in the right place.

- **Where a memoized callback cannot go.** A4, finished 2026-09-03. The tree
  went from 121 `Callback::from` against no `use_callback` to 88 against 43,
  and the remainder is mostly **not convertible**, which is worth knowing before
  somebody counts the file again and thinks it half done. A hook cannot be
  called conditionally or in a loop, so a callback stays `Callback::from` when
  it is built inside a `map` over rows, inside a factory closure the body calls
  more than once (`clock.rs`'s `option`, `help.rs`'s `turn` - these read as
  top-level because they are indented as though they were), inside an `if let`
  (`channel_select.rs`), or **after an early return**.

  `help.rs` is the one to leave alone: its two are below the
  `return Html::default()`, so converting them in place is the conditional-hook
  abort that took out seventeen tests as D1. `state.rs` (10) and
  `ui/context_menu.rs` (4) are the largest remaining holdings and neither is a
  function component, so neither was ever this item's.

  The trap that nearly shipped is in `AGENTS.md`: a memoized closure freezes
  everything it captures, so it must never read a value that changes between
  renders - not a `UseStateHandle`, and not a plain `let` computed in the body.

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
