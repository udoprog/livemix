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

## Phases, and who has what

**Every phase is finished as of 2026-09-03 and the table is gone with them.**
There are no workers standing; re-establishing them is `/livemix-team`. What the
arrangement was worth, for whoever sets one up again:

- **Split by crate** - browser to one worker, server and the wire to another.
  Two sessions editing one crate is how the collisions recorded in `AGENTS.md`
  happened, and a third worker had no lane of its own precisely because the
  split has only two sides; it took items the other two were not holding, checked
  for file overlap first.
- **One item at a time**, handed over when the last is reported. A worker is not
  handed a phase. **Clear your context between items** - the reasons are in
  `/livemix-team`, and the short version is that a finished item's context is
  re-sent on every request for the rest of the session.
- **The e2e suite is the lead's**, and it wants the main checkout: a worktree has
  no submodules, so `trunk build` fails there and the suite cannot run at all.
  A worker-written browser test, or a rename touching l10n, arrives unverified by
  construction. Run it before merging, or merge knowing that - but decide, rather
  than assume a green `cargo test -p web` means anything about the browser.

## Live state

**2026-09-03, end of the lead's pass. Everything is green and there are no
workers standing.**

| suite | result |
|---|---|
| `cargo test -p e2e` | 273 passed, 0 failed |
| `cargo test -p livemix` | 615 passed, 0 failed |
| `cargo test -p web` | 251 passed, 0 failed |
| `cargo test -p api` | 174 passed, 0 failed |
| `cargo check --workspace --all-targets` | clean, no warnings |
| `cargo fmt --check` | quiet |

`cli` is excluded from the sweep and run on its own when the tree is quiet - it
hangs under load, which is upstream and written up under *Operational*.

**The standing rule this section exists for: re-run before re-diagnosing.** On
2026-09-02 this file carried a list of 24 failures; when the suite was finally
re-run, 21 of them had been fixed by commits that landed after the run which
recorded them, and nobody had asked the suite since. **A stale failure list reads
exactly like a live one.** The run that produced a failure list is part of the
finding, because a list read a day later describes a tree that no longer exists.

**One flake was found and it was not a flake.** `settings::a_set_aside_take_is_put_back_onto_a_lane`
passed alone and failed in two of four full runs, which read as load until the
captured output named the assertion: the restored take's row had not left the
list. The desk answers that request off a blocking task, so the browser's
immediate re-ask of the list was being answered before the file had moved. It is
`Global::when_done` now, and the rule is in `AGENTS.md`. **A test that passes
alone and fails in the suite is worth the capture rather than the shrug.**

## Refactoring

**Empty as of 2026-09-03.** Groups A to D held the year's refactoring queue and
every item in them has landed or been closed; what each was worth is under
*Decisions kept*, and what each did is `git log`. The grouping was worth having
and is worth rebuilding when there is a queue again - **A** for a rule
`AGENTS.md` states that the tree does not keep, **B** for files big enough that
two items touching them serialize, **C** for guards that catch the next one
rather than reading for it, **D** for defects whose diagnosis is already done.

Two notes from the survey that outlived their items. **Prefer naming a function
to citing a line**: a merge that adds or removes a `use` shifts every number
below it, and A1 did that across 63 files at once, which made every line number
in this file wrong on one afternoon. And **count by parsing, not by grepping**:
skipping whole `#[cfg(test)]` items rather than stopping at the first one, and
resolving SCSS `&-suffix` nesting, changed two of this survey's answers
materially - the browser's panic count went from about thirty-five to
seventy-four.

## Decisions kept, so nobody re-litigates them

- **A view reads and assembles; it does not build.** A3, finished 2026-09-03 and
  pruned. Every file that draws on the meter frame has been done - `meter.rs`,
  `rta.rs`'s constants, the whole `tracks` family, the transport bar, `Block` -
  and the plugin editor was taken off the frame rather than amortized. Four
  things learned, in the order they are worth reaching for:

  - **Reach for a static before a cache.** `data-midi={props.midi.to_string()}`
    allocates to say "true"; `said(bool)` says it for nothing. A cache is what
    you need when the value is genuinely computed, and it has to be kept in step.
  - **Where a window redraws for one moving dot, move the dot.** The plugin
    editor was redrawing every parameter row of the open plugin sixty times a
    second because the dynamics curve was handed its levels from above. The curve
    takes the frame itself now and the editor is off it - which made every
    counted allocation in that file moot rather than amortized.
  - **A callback that captures a value cannot be held; one that carries a
    question can.** The timeline's wheel captured the span, so it could not
    outlive a zoom; it carries a fraction now and the view multiplies. The
    clock's press captured the reading it would open with; it carries
    `EditHere`. A take's press carried `draggable`, which the view had to look up
    and `update` could look up itself. Each of those turned a per-frame
    allocation into a held one, and each reads better besides.
  - **Key a cache on its inputs, not on a message to drop it at.** A take's
    tooltip is held beside the take's place, length, rate, lane name and width
    mismatch. Dropping it on `Msg::Changed` would have been simpler and wrong:
    that message carries the transport, so it arrives at nearly frame rate and
    would have thrown the cache away about as often as it was filled.

  **What is left is a measurement, not code** - see *Operational*. The varying
  half of `rta.rs` (per-bar `x`, `y`, `height`, fill) and the two big windows
  (`settings.rs`, `dsp.rs`) are not on the frame, and this item's own rule is to
  measure before a large fix.

- **An answer that carries no samples says whether it is one.** D2, closed
  2026-09-03 and pruned - **on the cause being removed, not on a sighting**.
  `SnippetPeaksResponse` gained `answered`, which is false where the desk had
  nothing to read from: no tracks directory yet, no such take, a summary it could
  not open. Before it, all of those came back as a bucket, an origin and no
  samples - the same three fields a take that is genuinely silent over the
  stretch answers with - so a lane absorbed the first as the second, drew flat,
  and never asked again.

  **That is the whole of D2's chain**, and it is why the item could not be closed
  on the fix that landed before it: the bucket-unit defect was real, fixed, and
  had nothing to do with the reported take, which was never decimated. D13's
  retry-on-empty was a workaround for an ambiguity the wire had no way to
  express; `Tracks::resolved` reads the field now and the retry cap is only a
  backstop for a take nothing can ever be read for.

  **Reopen on a fresh sighting anyway** - nobody watched the original failure -
  but the first thing to check is no longer whether the lane retried. It is
  whether the answer said it was one.

- **A port names the controllers that read it, not the other way round.** A6,
  finished 2026-09-03 and pruned. `api::Controller` no longer carries
  `control`/`mouth`; a port carries `controllers`, and every question that used
  to be a scan over every controller asking *"is this port one of yours?"* is a
  field read on the port. `set_controller_config` is gone - it existed only to
  stop a browser clobbering two fields the server owned, and there is nothing
  left to clobber - and so is `restate_config`, which existed to write the
  reconcile pass's answer back onto the controller row.

  **The cardinality is the part the item got wrong, twice.** It specified
  `controller: Option<ControllerId>` on the port, and a first attempt reverted on
  discovering that a port may be read by **many** controllers - written down and
  tested in `shared/monitor.rs`, and the reason the MIDI log's subject is the
  controller rather than the port. That looked like a question for the user, and
  it was not: a list on the port expresses the model exactly, loses nothing, and
  needed no decision.
  **A blocker that is really a wrong assumption in the specification is worth
  one more look before it is escalated.**

  **What has to be said separately now.** A controller handed to
  `Application::with_controllers` - only tests do this - names ports that were
  never in a running desk, so its ports come in beside it through
  `with_controller_ports`. A desk's own ports come back from the database already
  saying which controllers read them, which is why the boot path needs nothing.

  **A controller can no longer name a port that does not exist.** That is a real
  loss of expressiveness and it cost eleven monitor tests, all of which were
  joining a controller to a port id that had no row; the test helper puts the
  port on the desk now, which is what a desk actually holds. Nothing in the
  product relied on it: MIDI arrives on ports the desk has.

  **Stored controller rows are dropped**, the row version having gone from 2 to
  3 - so a desk that had controllers configured will draw them fresh, with their
  ports made for them again by the reconcile pass. That is the standing decision
  on stored setups applied deliberately rather than noticed afterwards.

- **A set-aside take is named by a list of its own.** D5, finished 2026-09-03
  and pruned. A retired recording is named by the `removed/` list and by nothing
  else - not by a reference count, not by the undo step that could restore it -
  so its lifetime stopped being a history depth. Every path that sets one aside
  puts it in the list, undo eviction included; the two ways out are back onto a
  lane of its own, or off the disk on the person's say-so.

  **The lesson worth keeping is not the shape but the leak it closed.** *Who
  still names this recording?* was being asked in three places and answered three
  different ways - the sweep walked the history, the eviction asked only whether
  a lane played it, and the redo branch asked nobody. Each disagreement was a way
  for audio to be set aside while something could still bring it back, and the
  worst of them was silent: `History::recordings` read a snippet's **first part**,
  so the audio under a crossfade looked unreferenced. **One question wants one
  answer**; where you find the same question asked twice, expect the two answers
  to have drifted.

  **And a fixture that is only ever counted will be nonsense.** The e2e
  `retired` run seeded its set-aside take as 64 zero bytes, which passed every
  test that counted rows and failed the first one that read the file.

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
- **A browser profile over a metering desk, before any more frame work.** What
  is left of A3 wants it: the per-bar values `rta.rs` builds every frame are a
  rewrite of how the spectrum is drawn, and `settings.rs` and `dsp.rs` top the
  allocation counts while not being on the frame at all. Neither is worth doing
  on a reading. **Two questions the profile answers**: whether the analyser costs
  anything at a desk's usual size, and whether a window's redraw shows up at all
  beside the meters. A related one that is the user's rather than the profile's:
  rounding a meter's `cover` and `peak` would shorten the strings and cut how
  often the attribute changes at all, but it changes what is drawn, and a meter's
  smoothness is the sort of thing a person notices and nobody wrote down.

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
