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

- [ ] **Nothing on screen says the roll has gestures.** *Half-answered
  2026-09-05*: the settings window now carries **Keys and gestures**, which lists
  all four of the roll's `alt` chords among 55 bindings. That is the reference,
  and a reference is not discovery - a hand that does not know `alt` means
  anything does not go looking in settings for it. **The lane menu is still
  wanted**, and it is now the smaller half of this item.

  The original wording, which still holds: `alt` is the pitch axis
  — `alt`+wheel zooms it, `alt`+`shift`+wheel pans it, `alt`+drag sweeps a
  selection — and a hand that never holds `alt` never finds any of it. *Fit the
  notes* only appears in the lane menu once a lane has been zoomed.
  **Recommended: the lane menu carries them**, since it exists, costs no screen
  space, and is already where *Fit the notes* lives.

### The look

**From the visual review of 2026-09-05**, which ran the suite with `E2E_SHOTS`,
put the frames in front of `fable` subagents, and then traced every claim back to
the rule that produced it. **The 108 screenshots are at
`/home/me/.claude/jobs/febefd45/tmp/shots/`** and are worth opening before
picking any item up - each item below names the frame that shows it.

**The standard is the user's, given 2026-09-05**: *a modern and subtle look and
feel; a work space that is simple and efficient and non-intrusive.* Saturated
colour is a signal and is kept for things that are signals; contrast is spent
where meaning lives; one idea is drawn one way in both places it appears.

**Every one of those frames is the light theme** - headless Firefox renders
`prefers-color-scheme: light` and no e2e test sets `data-theme`. So anything
below that talks about dark comes from the token values and not from a picture,
and **the dark theme has never been looked at**. Forcing `data-theme` for one run
would close that cheaply, and the worker on the first item was told to do it.

- [ ] **Colour says the wrong thing.** *Claimed 2026-09-05*, and a box here
  says landed, not claimed. Six spellings of
  "on", with raw `$primary-color` on the view filters that are on all show while
  mute and solo get `block-variant`'s 30%; `--meter-unlit-color` translucent, so
  every meter ghosts its own green-amber-red ramp at silence; `Style::of_hue`'s
  0.72 saturation over an unreserved hue wheel, so a strip's name band is louder
  than its own meter and seeded bands land on the record red; three rules putting
  red where nothing is wrong (`.transfer-level-prominent`, `fader-thumb::after`'s
  hardcoded `#f63d3d`, `.tracks-playhead`); and `.member-token`'s
  `$light-text-color` on saturated fills, ~2.2:1 in dark and the only place that
  pattern is broken.

- [ ] **Geometry and the type scale.** All measured, none claimed.
  - `strip > .strip-row[data-grow='fader']` is `flex: 0 1 $fader-height`, so
    **spare height goes to an empty plugin chain and never to the fader** -
    ~220px of blank chain in `fader-tall.png`, ~465px in
    `send-strip-filled.png`. The fader is the thing a hand reaches for.
  - `.fader-tick` strokes `$text-color` at `height * 0.008` every 6px
    (`Drawn::of` in `components/slider.rs`), so **the ruler is the darkest object
    in the strip and gets heavier as the fader grows**. `fader-label` already
    took `$hint-color`; the ticks did not.
  - **A type token means three sizes**: the eight-step em scale sits on four px
    bases, so `$text-sm` is 12.6px in a menu, 9.8px in the matrix, 8.4px in a
    strip. `$text-note` and `$text-row` are 6% apart and both appear inside one
    `menu`.
  - **`.btn` breaks the padding rule `AGENTS.md` states outright** - uniform
    `padding: $padding` with `control-height`. Insets across same-rank controls
    run 10px, 6px, 6px, 6px, so a `toggle` and a `.btn` in one `.segmented` do
    not line their text up.
  - **Two spellings of a 1px edge** - real `border` on seven controls, inset
    `@include ring` on seven others, so a bordered control is 2px larger than a
    ringed one of the same nominal size.
  - `.entity-cell` is `$text-sm` and `.entity-input` is `$text-base`, so **a
    cell's text jumps about 40% larger when you click into it**.

- [ ] **A red-green eye loses a fact about signal flow.** Pre-fader against
  post-fader is `$danger` against `$success` **and nothing else** - no glyph, no
  position, no label - in `chain-drop`, `chain-slot`, and
  `.matrix .matrix-cell > chain-slot`. This is the one place on the desk where
  hue alone carries something a person needs. `.dsp-chart-column`'s bands and
  `.rotary.warn`/`.hot` are hue-only too, though the rotary's pointer angle still
  carries the value. **Leave the matrix's connected/off/impossible alone** - that
  one is carried by glyph shape and survives intact.

- [ ] **"Off" and "impossible" differ by 3% opacity**, on the two states a person
  scans a routing row for. `.link-toggle.off icon` is 0.15 against
  `.matrix-void icon` 0.12, and both are effectively invisible. Raise "off" to
  something legible and give "impossible" a different treatment rather than a
  fainter version of the same one. `routing-effect.png`,
  `matrix-device-voids.png`.

- [ ] **The knob's value ring never tracks the value.** `.rotary-dial::before`'s
  `conic-gradient` fills 45deg to 315deg with `--rotary-color` unconditionally
  and only `opacity` varies, so a knob at zero is a full green ring at 45%. The
  default colour is `$success-color`, which also means link-active, clear and
  connected. Sweep the gradient stop with the value on a neutral track, and give
  the ring a colour that is not the success one. `knobs-on-a-surface.png`.

- [ ] **Colours that ignore the theme.** `$plot-background-color: #14161a` is a
  literal used by five plot surfaces - the only dark ground in the light theme,
  square-cornered against rounded panels. Its companions assume it, so the
  darkness is deliberate; whether the hole punched in the page is, is the
  question. Separately, six raw `rgba($dark-color, ...)` sit where every
  neighbour uses `theme.lift`/`sink`: `.tracks-take.selected`'s ring, `.stale`'s
  hatching, `.piano-row-black`, `.piano-row-octave`, `.surface-remove`. They read
  in light and wash out in dark.

- [ ] **Motion disagrees with itself, and one cue animates to nothing.**
  `@keyframes control-learning` takes its 1px outline to `transparent` at 50%, so
  **for half of every cycle nothing says the desk is waiting for you** -
  `midi-learning.png` caught it mid-cycle showing no indication at all. The three
  attention animations also disagree: `record-pulse` and `control-learning` are
  1.4s ease-in-out, `toolbar-solo-blink` is 1s `steps(1, end)`, a hard flash and
  the loudest motion on the desk.

- [ ] **One idea, drawn twice or more.** Each is small; together they are why the
  surface does not read as one system.
  - **Four "drop here" recipes**: `@mixin drop-target`,
    `.window-dock-drop-region`, `.window-joining`, `.tab.tab-ghost` - and the
    dock one covers a quarter of the screen.
  - **Three green/amber/red triads**: `$success/$warning/$danger`, `$plot-*`,
    `$meter-*`. They roughly agree in dark and diverge badly in light, where one
    "clear" state is drawn `#2b7526` in one place and `#87e475` in another.
  - **Three swatches**: 0.85em circle, 0.75em square, 6px square.
  - **Two tabs in one window**: `.window-tabs > .tab` explicitly undoes `.tab`'s
    ring and replaces its active wash with plain `$raised-color`.
  - `.bus-token` is `$warning-color` while `$bus-color` exists and is what
    `block.sources` uses, so **a bus reads as a warning in the DCA editor and as
    itself in the strip**.
  - `.help-hit` and `.help-hit-current` are `$warning-color`, which in light is
    near-identical in value to `$solo-color` - **the manual's search highlight
    reads as the solo treatment**.
  - `@include reading` dresses `input.transport-clock`, which is editable, the
    same as four readouts that are not.
  - `block.solo` and `block.solo-safe` share one `block-variant($solo-color)` for
    two different states.

- [ ] **Two places where a long name starves what the page is for.**
  `.data-table`'s key column is `auto` and unbounded, so one long window id
  renders every value as four characters on `raw-page.png` - a page that exists
  to show those values. And `.group-title` is the only monospace heading in the
  application, inside a `width: 0; min-width: 100%` box, so **"Buses" renders
  "B…" over a one-strip group with 800px of empty mixer beside it**. That one is
  not the rig: the window is 1265px wide.

- [ ] **Six raw pixel grip sizes in `_tracks.scss`** - 4, 6, 6, 7, 8, 8 - none
  off `$padding-*`. `AGENTS.md`'s *a value off the scale is a bug* is written
  about `gap`, and these are **hit targets**, where the argument is stronger.

### Keys and gestures

**Opened 2026-09-05**, when the catalogue landed (`c6c0b441`) and the reading it
took turned up two things that were not listing work. This is also where a later
pass at *changing* a binding belongs: `Binding` already carries an `id` that a
stored rebinding would be keyed by, and `chords` is a list because taking one
away is what a rebinding does.

- [ ] **`Home` and `End` on a focused fader do two things at once.**
  `transport.rs`'s document listener bails only on `INPUT`, `TEXTAREA`, `SELECT`
  and `contenteditable` (`ui/keys::is_typing`) - but `<fader>` is a custom
  element carrying `tabindex="0"`, and `slider.rs`'s key handler calls
  `prevent_default` without `stop_propagation`. So `End` on a fader that holds
  the keyboard takes **the fader to the top and the transport to the end of the
  last take**; `Home` does the pair at the bottom. Either the fader stops the
  event, or `is_typing` becomes *something has the keyboard on purpose* and
  answers for `[role="slider"]` too. **The second is the better question and the
  wider change**, which is why this is an item rather than a fix already made:
  found while writing the catalogue, and a listing job does not get to change
  what a key does.

- [ ] **Three timeline rows read *Drag* and are told apart only by their
  wording** - moving a take, trimming its edge, and reordering a lane by its
  head. The catalogue is honest about this because the code is: one `Act::Drag`
  with a different target. Nothing is wrong today; it is a reference and the
  wording carries it. **But a rebinding pass cannot separate them**, because
  `Chord` has no field for the thing the gesture is made *on*. Worth knowing
  before somebody promises rebinding and discovers the model cannot express the
  three most-used gestures on the surface.

### MIDI playback

**From the adversarial review of `origin/main..main`, 2026-09-05**, and claimed
the same day. **Every one of these was traced from source and none was
demonstrated** - that review ran no tests, by its own account, because nothing
existing covers two overlapping takes or a lane muted mid-take. So each is a
claim until a failing test says otherwise, and an item that turns out not to
reproduce is closed by saying so, not by a fix. A fix for a defect that was not
there is worse than the report was.

- [ ] **Two overlapping MIDI takes feed the playback ring out of frame order.**
  `store::play_events` walks the takes in the order `play` sorted them, which is
  `(ord, at, id)` - and `ord` is *recording* order, one past the highest on the
  lane. Two takes that overlap in time therefore write their windows one after
  the other rather than merged, so the ring carries frames that go backwards,
  and `Playback::poll_events` reads it sequentially and **breaks** on the first
  record it is not due to play. What follows either stalls for the rest of the
  window or arrives all at once at offset zero. An ordinary punch-in is enough.
  The audio side sums stacked takes; the MIDI side has no merge, and nothing
  asserts the ring is monotonic in `frame`. Merge on the disk side and sort by
  `(frame, rank)` - `midi::rank_of` already spells the rank - with the buffer on
  `Scratchpad`, because the audio thread may not allocate. `play`'s own sort by
  `ord` is right for audio, where it decides crossfade layering, so it stays.

- [ ] **Unmuting a MIDI lane mid-take fires everything it missed in one cycle.**
  `poll_events` returns early while `!audible`, leaving `pending` and `taken`
  untouched and never draining, while `position` goes on advancing. Muting does
  not move `arrangement` - `arrangement_of` hashes snippets and the note
  revision, not `Track.muted` - so nothing clears the state. On unmute every
  buffered record is in the past, so each is emitted at offset zero: up to
  `EVENT_COUNT` in one cycle and the rest counted as dropped. This lands on the
  one control this file records as actually acting on a MIDI lane. Keep draining
  and keep advancing `taken` while inaudible, without pushing to `out`.

- [ ] **`ready` on a `Playback` may no longer mean "has an audio block".**
  `poll_events` sets it for a MIDI lane, and the audio accessors do not filter on
  signal, so a MIDI lane is handed to `fold`; `Playbacks::want` reuses a
  `Playback` by id across a format change without resetting `block`. **Two things
  decide this and neither is established**: whether a MIDI-targeted
  `PortChannel`'s buffer ever reaches the transport, and whether re-pointing a
  lane at a differently-signalled target is reachable from the surface. Adjudicate
  before changing anything; the invariant is muddled either way.

- [ ] **A ring-full during `play_events` may rewind `read_to` and duplicate.**
  The failed write sets `read_to` to the frame that did not fit, so messages
  already written at higher frames are written again next pass - a duplicate
  strike whose release arrives once, which is a latched note. No realistic
  trigger was constructed; it wants 256 KB of MIDI inside one read-ahead window.
  **Likely closed by the two items above**, and the honest outcome may be to say
  so rather than to write code.

### Note edits and undo

**From the same review, same day**, and claimed the same day except where said.
The same rule applies: traced, not demonstrated. Both races want a
**multi-threaded** runtime to show at all - a test that passes on a
current-thread one proves nothing, which is the trap `AGENTS.md` documents under
*The browser suite cannot see an ordering bug*.

- [ ] **`undo` and `redo` are still not serialised, and the failure path hands
  another task's step back.** `54af8b63` moved the cursor under the lock, which
  stops two tasks claiming the *same* step; it did not serialise the work.
  `apply_undo` and `run_all_note_work` are both outside the lock and there is a
  task per request, so two undos claim two indices and apply them in either
  order - and `Undo::PlaceSnippet` carries *absolute* placement, so two undos can
  leave a take where one undo would have. Worse: when `apply_undo` answers `None`
  the cursor is restored with a blind `at = index + 1`, overwriting a claim
  another task made, re-exposing a step whose inverse has already been written
  back. The next undo then applies a redo. **That is the class of bug `54af8b63`
  set out to fix, reintroduced in the failure path.** An async mutex across the
  whole sequence, and a compare-and-set rather than a blind write.

- [ ] **A note edit is an unserialised read-modify-write of the whole `.lmid`.**
  `run_note_work` opens the file, computes a rewrite and writes it back with
  nothing holding the recording. A drag followed by a velocity nudge - or an edit
  racing an undo that carries note work - both read one snapshot and the second
  write loses the first, while `edit_notes` has already answered true and pushed
  an undo step describing a change the file no longer carries, so undoing it
  removes notes that were never added. Serialise per `RecordingId`. A revision
  carried on the request would also do it but changes the wire, and the draw
  gesture is being built on that request right now.

- [ ] **`Take::edited` accepts a zero-length note and makes one that never
  ends.** The strike and the release land on one frame and the release sorts
  first, so the re-read leaves the note open to the end of the take. The browser
  clamps to `MIN_LEN`; the server validates `add` not at all. Same shape for a
  pitch above 127, which `edited` masks when writing while the undo step keeps
  the unmasked value, so its `key()` matches nothing coming back. A creation
  gesture is landing, which makes an unvalidated `add` more reachable, not less.

- [ ] **`EditNotes` answers `Empty` whether or not the edit was taken.**
  `web.rs` drops the `bool` that `edit_notes` returns, so a refusal - a take
  still recording, a part out of range, a file that would not read - is
  indistinguishable from success and the roll goes on drawing the optimistic
  result. The existing test calls `SharedState::edit_notes` directly and cannot
  see it. **Unclaimed, and deliberately held**: the fix changes what the request
  answers, and the note-draw gesture is being built on that request. It is worth
  one round of wire churn, not two, so this waits for the roll to land and then
  goes in with whatever else the reply should carry.

## New tasks

**The intake.** Provided as written - by the user, or by an investigation
running alongside - and the lead vets each one and files it under a group above,
or opens a group for it. An entry sits here only until it has been read.

- **What the first adversarial pass did not reach**, recorded 2026-09-05 so the
  next pass does not have to rediscover its own edges. The pass covered the MIDI
  recording and playback path, the piano roll, undo, and the request handlers,
  and produced the two groups above. It left:

  - `plugins/pitch.rs` and `plugins/shift.rs`, 1,374 new lines, scanned for
    panicking operations only - the indexing is bounded and the float casts
    saturate. **The DSP itself is unreviewed**: whether the shift tracks pitch,
    whether the window locking is right, whether `OCTAVE_MARGIN` is well chosen.
    That is a listening job as much as a reading one.
  - `sweep/src/colours.rs` and `tools/src/main.rs`, not read at all.
  - The component and stylesheet extraction run - `readout.rs`, `raw.rs`,
    `inline_toggle`, `toolbar`, `clock`, `_glyphs.scss` - checked for selector
    contracts on the piano-roll surface only. **Whether every `data-test` an
    older browser test depends on still lands where the extraction left it was
    not verified.** The cheap gate is `cargo test -p web` for the l10n pair,
    which needs no browser, then `cargo test -p e2e -- --last-session`.

- **The long form of "which side is this channel" is a fourth spelling, and it
  is the only localized one.** `components::control::channel_name(channels,
  channel, l10n)` answers mono / left / right / channel N through Fluent, handles
  more than two channels, and titles the polarity controls. `channel_side`,
  landed 2026-09-05, answers the same question as bare ASCII `M`/`L`/`R` for
  labels and column heads with no room for a word. The two are deliberately
  different lengths and nothing says so - and **whether the short form should be
  localized at all is a question rather than work**: a language that does not
  write left as `L` has no answer here today.

- **`Port::channel_label` and `Port::absent_channel_label` still spell `L`/`R` by
  hand.** Both in `state.rs`, and both the *full* label - `"{name} {side}"` -
  rather than the side alone, which is why they were left out of the
  `channel_side` unification. They disagree with each other on purpose, and the
  purpose is worth re-checking rather than removing: `channel_label` returns the
  bare name for a mono port, while `absent_channel_label` always appends a side,
  because it names a channel the port does *not* have and so cannot ask the
  port's own width. Passing it through `channel_side` would make it say `M` for a
  channel that is missing, which is wrong. If they stay hand-written, the reason
  belongs beside them rather than in this note.

- **`.chain-slot-glyph` is `.toolbar-glyph` at a different height.** Both in
  `_glyphs.scss`, both sizing an `<inline-toggle>` against the same three element
  declarations; the chain one is `height: 80%` and adds
  `--icon-color: currentColor`. **Deliberately not collapsed** with
  `.toolbar-press` on 2026-09-05, because the height is the whole point of each
  and a shared base whose one distinguishing property is always overridden is not
  obviously better than two rules. Recorded so the next reader knows it was
  looked at and left.

- **Six things the visual review saw and could not trace**, 2026-09-05. Each
  needs somebody to find the rule before it is work, and the first is the one
  that would cost most at a desk:

  - **Mute rows drift out of horizontal line between strips of different kinds**
    - y≈369 against y≈427 in `strip-layout-columns.png`. Probably an optional
    row pushing into the flexible chain rather than reserving a slot. Mute and
    the fader's 0 dB mark are the two things a person scans horizontally across
    a mixer, so this is worth the tracing.
  - Window titles **wrap inside `.window-title-lone`'s fixed
    `height: $title-height`**, which should clip rather than grow, and the two
    panels' bodies then start at different heights (`transfer-meters.png`).
  - `∞:1` clipped at the expander panel's right edge, and the plugin panel's
    right gutter differs from the DSP panel's, ~11px against ~24px. **May be the
    320px rig.**
  - "Minilab3: MCL" clipped mid-glyph with no ellipsis
    (`routing-output-feeds.png`).
  - Several close greys used as filled control backgrounds in the settings panel
    that do not look like one token, unmeasurable from a PNG.
  - Two nested scroll regions in the manual, and content clipped at the panel's
    top and bottom with no rule or fade (`help-rules.png`).

- **Four pages have no `driver.snapshot(...)` anywhere, so nothing has ever seen
  them render**: the DCA pages, the logs page, the layout editor and the language
  picker. Noticed 2026-09-05 when the visual review could read their stylesheets
  and nothing else. Not an argument for snapshotting everything - it is an
  argument for knowing which parts of the surface no picture covers.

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
