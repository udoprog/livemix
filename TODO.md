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

### Compatibility weight to drop

**Backwards compatibility is not a goal here. The user's standing decision,
restated 2026-09-03: livemix is in progress and nothing has to read what an
older build wrote.** `AGENTS.md`'s *Workflow* has said it all along - *do not
contort a design to preserve a stored shape or an existing seam* - and every
item below is a place the tree contorted anyway. **A stored row that stops
reading is the accepted cost**, not a reason to stop; say in the commit what
stopped reading, so nobody meets it as a surprise.

Two shapes are *not* weight and should not be added here. A version envelope
whose unrecognized version reads as nothing is how a shape is **dropped**, not
how it is kept. And a field that is additive and defaults costs nothing and
contorts nothing. What belongs here is a design bent to fit a row that was
already written.

- [ ] **`Rule::All` and `Rule::Any` are shaped by what serde wrote, and the
      migration that forced it is gone.** Both write `rules` with
      `#[musli(Text, default, skip_encoding_if = crate::is_default)]`
      (`api/src/rule.rs`, on the `Rule` enum) because the old `graph_links.rules`
      column was serde's and serde omitted an empty list. The dated migration
      that copied that text verbatim has since been deleted - the directory
      holds the base schema and nothing else - so nothing in the tree now says
      why those attributes are there.
  - [ ] Drop `default` and `skip_encoding_if` from both variants.
  - [ ] Keep `api::tests::a_rule_survives_the_wire`, which covers both empty
        rules, and confirm it is still the thing that goes red.

  **Read this before touching it, because it has already cost a silent defect.**
  `Text` on those attributes is load-bearing: unqualified, the attribute took
  `rules` out of the *binary* encoding as well, and a variant of a tagged enum
  whose every field is skipped is one the descriptive decoder reads off the end
  of - so every request carrying an empty rule was refused by the server without
  a word, and **adding a rule did nothing at all**. Removing both attributes
  together is safe, because the field is then always written. Removing one and
  leaving the other is how that comes back. **What it costs:** a graph-link rule
  written before this stops decoding, so its keyed row is skipped and the rule
  is made again.

- [ ] **A mapping stores `enabled` inverted, as `muted`.** `MidiMapping::decode`
      reads `enabled: !stored.muted` and `encode` writes `muted: !self.enabled`
      (`api/src/midi_mapping.rs`), with `VERSION` held at 3, so that a row
      written before the switch existed reads as a mapping that works rather
      than one that has gone silent. The model field and the stored field have
      meant opposite things ever since, and every reader has to hold the
      negation.
  - [ ] Store `enabled` as `enabled`, and delete both negations.
  - [ ] Bump `VERSION` to 4.
  - [ ] Say in the commit that stored mappings are dropped.

  **This is the one item with a cost the user meets directly**: it would be the
  fourth time this desk has taken somebody's mappings. It is on the list because
  the decision above says the shape beats the hoard, not because the cost is
  small - and if that trade is wrong for mappings in particular, this is the
  item to say so on rather than the rule to bend.

- [ ] **`OldRoutingSide` exists only so a test can produce a row of a retired
      vintage.** `web/src/ui/window/routing.rs` holds the `#[cfg(test)]` type,
      `window/mod.rs` re-exports it under `#[cfg(test)]`, and
      `a_routing_side_stored_before_the_merge_still_shows_the_machine` asserts a
      side written before the patchbay was folded into the matrix still comes
      back showing the machine. It also made the window split dearer than the
      rest of it: the type and its re-export both had to stay `#[cfg(test)]`
      through the move, which that commit says outright.
  - [ ] Delete the type, the re-export and the test.
  - [ ] Then ask whether `RoutingSide`'s `shown()` default and the fields
        defaulting under it are still doing anything, and drop what was only
        ever there so an old row would answer.

  **What it costs:** a routing window stored in the old spelling comes back on
  its defaults.

- [ ] **`RoutingEnd` spells a port as a bare id** because that is all an axis
      could name back when it was two `PortId`s, *"so everything stored then
      still reads"* - its own words, on `impl fmt::Display for RoutingEnd` in
      `web/src/ui/window/routing.rs`. A token that means one thing by omission
      is exactly the shape to undo once nothing old has to read.
  - [ ] Give a port the explicit prefix every other end already carries.
  - [ ] Follow it through `StoredFilter` and whatever keys a window by the
        token.

- [ ] **`ControlAddress` accepts a second spelling so a surface stored by an
      older build still reads, and it is one line.** Read 2026-09-03, and the
      hedge this item used to carry is answered: there **is** something to
      remove, and it is cleanly isolated. Every identifier in every
      `ControlAddress` / `RouteAddress` variant funnels through the private
      `id()` in `api/src/control.rs` - 17 call sites, none of them parsing an id
      any other way - which decodes base64 and then falls back to
      `input.parse().ok()`. **That last line is the whole of the old spelling.**
  - [ ] Drop the `input.parse().ok()` fallback, so `id()` is base64 only.
  - [ ] Delete `a_decimal_identifier_still_reads`, and correct `id()`'s doc
        comment - *"however it is written down"* stops being true once there is
        one way again.
  - [ ] Then ask whether `id()` still earns its place. It hand-rolls what the
        `id!` macro's own `FromStr` already does and exists as a function of its
        own **only** to add the fallback - but it answers `u64` where `FromStr`
        answers a typed id, and the call sites read `PortId::new(id(rest)?)`, so
        folding it away is a second change rather than a free one.

  **The fallback is load-bearing, not incidental overlap.** `PortId::from_str`
  and its siblings are base64 only and reject a short input, and `"7"` fails
  `decode_slice` outright - `written` stays 0 through the `unwrap_or(0)` - so
  without that line an address fails to parse rather than being caught by some
  other branch.

  **STOP: this is a decision, not a cleanup, and the item was wrong to read as
  one.** Found 2026-09-03 on picking it up. The decimal spelling is not only
  what an old row holds - it is what a **person types**. `AddressField` is a
  text field in `midi_mapping_config.rs`, and its own tests walk `"in:"`,
  `"in:7"`, `"in:7/"` as someone typing; a surface payload
  (`surface_view.rs`) carries addresses a person may write by hand as well.
  Base64 ids are eleven unreadable characters, so removing the fallback means
  `in:7/gain` becomes `in:AAAAAAAAAAc/gain` at the keyboard.

  **So the question is not compatibility at all**, and the standing decision
  above does not settle it: **should an address be typeable in decimal?** If
  yes, this item goes and `id()`'s doc comment should say the fallback is an
  input convenience rather than a legacy spelling - which is what made it look
  like weight. If no, the fallback goes and `AddressField` needs a way to pick a
  strip rather than spell one. **Not started, pending that answer**, and the
  seven tests across `control.rs`, `address_field.rs` and `surface_view.rs` that
  type decimal ids are the size of the change either way.

  **Not in scope:** `channel_from`'s plain-decimal parsing of `from` and `to`.
  That is the current format for a channel number, not an id spelling.

- [ ] **Re-justify the text-stored mapping address, or change it.** `AGENTS.md`'s
      *What is stored, and how* says a mapping stores its address as text and
      *should keep doing so* because every row already written holds text - a
      compatibility argument, which no longer counts. Text may well still be
      right, since a `ControlAddress` is a path and round-trips as one. Take the
      decision on the merits and write it down in those terms, or change the
      shape.

- [ ] **Sweep the rest of `api` for rows kept readable rather than shapes kept
      right.** The tell is a test named for what an older build wrote, and grep
      finds the candidates before anybody reads a line: `peer_config.rs`'s *A row
      written before there was an address to store still reads*, `lib.rs`'s *A
      port written before ports had a signal is an audio port*,
      `solo_config.rs`'s cue-follows-mute default, `graph_config.rs`'s launch
      default, `controller.rs`'s two, and `livemix/src/config.rs`'s *A take
      written before a take could play more than one recording*.
  - [ ] Sort them into the two kinds first: **a default that costs nothing**
        stays, **a shape bent to fit an old row** goes.
  - [ ] Take the second kind one commit at a time.

  **Not as one sweep across every file.** Each of these exists for a different
  reason, and a single commit touching nine of them cannot be reviewed.

### What the routing and mixer views draw

Four found by an investigation on 2026-09-03, each traced to the function that
does it. **Unowned.**

- [ ] **Routing's *Show everything* button paints no glyph.** The `clear` closure
      in `Routing::filters` (`web/src/components/routing.rs`) gives its icon span
      `icon matrix-filter-icon matrix-filter-act-icon`, and none of those is a
      glyph name in `_icons_generated.scss`, so nothing is drawn. Its siblings in
      the same function pass `which.icon()`, a real `RoutingKind::icon()` name.
  - [ ] Give the clear button a glyph class the way its siblings do.

  **Note what did not catch this.** `classes.rs` asks whether a class resolves to
  a rule, and `matrix-filter-icon` does - it is one of the classes the child
  selectors were converted into. *Naming no glyph* is a different failure from
  *naming no rule*, and the audit cannot see it.

- [ ] **Controller settings draws *Feedback to* when feedback is off.**
      `ports_field` in `config.rs` builds the `config-controller-feedback`
      `port_row` unconditionally, never gating it on `held.feedback` - the flag
      `Msg::SetFeedback` / `controllers::set_feedback` sets.
  - [ ] Wrap that `port_row` in `feedback.then(|| ...)` so the row is absent
        rather than empty.

  **The row is drawn for a port that does not exist**:
  `reconcile_controller_ports` branches on `held.feedback` and makes a `mouth`
  only when it is on, which `AGENTS.md` states under *A controller, its
  protocol, and the ports that name it*.

- [ ] **The feeds and sends bar is a one-off rather than the filter language the
      app already has.** `Mix::showing_row` (`web/src/components/mix.rs`) draws a
      standalone `.matrix-filter` button with a hardcoded `eye`/`eye-slash` and
      the channel's name as plain, uncoloured text. The pattern to copy is
      `Routing::filters`'s *narrowed to* chip - `.matrix-filter-chip` with
      `style={style.port_style()}`, which is what drives `--port-color` in
      `_matrix.scss` and `_entity_table.scss` - beside the segmented
      `.matrix-filter` row.
  - [ ] Rebuild the bar on the chip and the channel colouring.
  - [ ] Keep the clear press; it is the only way back out of a given-over mixer.

- [ ] **The feeds and sends lists lost the mixer's grouping by kind.**
      `Mix::direction_strips` puts one flat list under `mix-group-sends` /
      `mix-group-receives`, because `Mix::route_strips` chains the subject strip
      and `route_far_strips`'s output into a single `Vec` with no boundary. An
      ordinary mixer groups by kind through the `Group` enum (`mix_view.rs`),
      each in its own titled `<group>`.
  - [ ] Keep the per-kind grouping when a mixer is given over to routes.
  - [ ] Put the subject strip in a group of its own, on the side its direction
        puts it - the fed strip stands to the right.

### Undo has to name everything an edit made

- [ ] **Separating a crossfade and undoing it leaves a take behind.**
      `Store::part_snippet` (`livemix/src/shared/shared/state/tracks.rs`) mints a
      new `Snippet` for each part it splits out, but remembers only an
      `Undo::PlaceSnippet` for the **original** id. `apply_undo`'s
      `PlaceSnippet` arm restores that one id, so every newly minted part stays
      live on the lane after the undo. `join_snippets`, the inverse, gets this
      right: it records `Undo::Batch([placed(snippet_id), placed(onto)])`.
  - [ ] Have `part_snippet` record an `Undo::Batch` carrying a `DropSnippet` per
        id it minted, mirroring `join_snippets`.
  - [ ] Cover it with a test that separates and undoes, and counts what is on
        the lane.

  **This is not the retired-recording work.** That was disk-level bookkeeping -
  who still names a file. This is the live in-memory step, and it is the same
  shape as the leak recorded under the takes rules in `AGENTS.md`: an operation
  and its inverse answering the same question differently.

### A listed row needs a key

- [ ] **Two lists are drawn without one, and one of them holds per-row state.**
      `rules.rs`'s `rule_row`, rendered in `section()`'s `{for rows}` loop,
      carries a per-id draft through `self.drafts.get(&id)` and has no `key` -
      which is exactly the symptom that gets reported as a row keeping the text
      of the row above it. `plugins.rs`'s `outs_panel` is the other: neither its
      per-output rows nor its per-tap chips are keyed.
  - [ ] Key both, following the convention already in the tree -
        `Key::from(id)` in `tracks/lane.rs`, `format!("...-{id}")` in `mix.rs`.
  - [ ] Then look at `dsp.rs` and `routing.rs`, which use no `key=` in any
        `{for}` loop at all. **Look rather than assume**: their loops draw
        bar-graph and matrix-row content rather than reorderable per-entity
        siblings, so they may be right as they are.

  **The mixer's strips are not the problem, and were checked.** `Mix::strip()`
  already keys every strip by id - `dca-{id}`, `bus-{id}`, `port-{id}` - DCAs
  included.

## New tasks

**The intake.** Provided as written - by the user, or by an investigation
running alongside - and the lead vets each one and files it under a group above,
or opens a group for it. An entry sits here only until it has been read.

## Open decisions - the user's, not a worker's

None of these is work. Each is a question that has to be answered before the
work under it means anything.

- **The controller model: is a protocol per link still wanted?** An interview on
  2026-08-28 specified **three** links, with a protocol per connection and a port
  heard by any number of controllers. What got built has **two**, and `AGENTS.md`
  states it under *A controller, its protocol, and the ports that name it*: a
  controller carries one `protocol` and no ports at all, and there is no
  `Connection` type anywhere in `api` or `livemix`.

  **Half of what that interview asked for has since arrived by another route.**
  `api::Port::controllers` is a **list**, so a port read by more than one
  controller is expressible today, and the monitor is tested on it. What is still
  not expressible is **a surface half in MCU and half in raw MIDI**, because the
  protocol is read off the controller and never off the link or the device.

  So the question is narrow: **is one surface speaking two protocols something
  this desk should be able to say?** If it is, that is a model change - a
  protocol on the link, and a matrix cell showing which - and it wants writing as
  a work item. If it is not, this entry goes.
- **Should a mistyped address be marked?** `address_field.rs` writes `mistake`
  on an address that parses cleanly and names nothing - `Standing::Absent`, the
  one case the field's own tests say is worth marking - and **no rule styles it**,
  so the marking has never shown. Found 2026-09-03 when the class audit learned to
  read `then_some`. It is on the allowance list rather than deleted, because the
  name says what it is for. Give it a colour, or drop the class and accept that
  the field says nothing about an address that names nothing.
- **Should the titlebar you would join light up?** `.window-joining` is written,
  styled (`_window.scss:124`) and **can never render** - the guard that sets it
  is `&& tabs.is_none()`, and the condition before it is exactly the one that
  gives the window a tab strip, so the two are mutually exclusive. Proved
  2026-09-03, while auditing selectors that only ever assert zero. The test
  that covers this area is
  called *a titlebar is the drop region and the body is not*, so the highlight
  reads as intended rather than abandoned. Two ways out: drop the
  `&& tabs.is_none()` and let the title light during a tab drag, or delete the
  class and its rule. **Not decided here, because it changes what is on screen
  during a drag and nobody has seen it either way.**
- **`.form-hint` shrank inside `.filter-bar`.** `.filter-bar` names 14px and
  `.form-hint` now names `$text-detail`, a ratio, so a hint inside the bar reads
  about 11px where it used to read 14px - the same size as the bar's own text.
  Arguably the improvement and arguably too small to read. Three ways out, in
  order of preference: leave it, give `.filter-bar` `1em` so the bar stops
  shrinking its subtree, or give the hint a ratio against the bar. Reaching in
  with `.filter-bar .form-hint` is ruled out.

## Operational - the user's to settle

- **Two of the user's own branches are still standing, and one is a live
  question.** Found 2026-09-02, checked again 2026-09-03. Both read **2 ahead,
  207 behind**, so whatever is done with either is a replay onto a tree that has
  moved a long way, not a merge.

  - **`worktree-routing-tweaks` is the question.** Two commits - *Say what a line
    carries, and reach a rule from the line it holds*, *Stand a turned line's
    press at the foot of its band* - and it conflicts in `routing.rs` and
    `en-US.ftl`, which is a single-writer file. **Read 2026-09-02, and the
    collision is positional rather than semantic**: the branch adds
    `toolbar-rules`, `window-rules-device`, `routing-line-rules` and
    `routing-line-rules-device` and removes the four `routing-empty*` strings and
    `graph-carried`, none of which the sends and feeds work touched, and its
    `routing.rs` work is in `probes`, `Line` and the `Component for Routing`
    impl, which that work mostly read rather than wrote. Two writers in one file,
    not two edits to one string. **Whether it is finished, abandoned or still in
    progress is the user's to say.**
  - **`worktree-cut-tool` is settled: superseded, and it wants deleting rather
    than merging.** Agreed with the user 2026-09-02. Its two commits are dated
    **29 August**; main's razor arrived **30 August** as `c9c8e5ed`, *"Show where
    the razor would cut while it is being aimed"*, which previews the cut while
    aiming. The branch is the earlier draft of work that was subsequently
    finished and landed.

  **The lesson from mapping its conflicts, which was wasted effort**:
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
  surface and to nothing on the audio side, which is the separate driver group it
  needs. The other half is a reading of a running system: which group
  `Midi-Bridge` is actually in, and the fact that this machine has
  `clock.force-quantum` set to 64 - which makes the per-node override inert, so
  the control would quietly do nothing.
- **A browser profile over a metering desk, before any more frame work.** What
  is left of the frame work wants it: the per-bar values `rta.rs` builds every
  frame are a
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
