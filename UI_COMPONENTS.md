# UI component unification — taxonomy and proposal

Written as a proposal; §§3–6 landed the same day (33 commits, `928431b8..HEAD`) and
are now how the codebase reads. **§4's `<col>` is `<column>` in the landed code** —
`<col>` is HTML's void table-column element and Yew refuses it as a container; the
Rust names (`col`/`col_with`) stand. `_flow.scss`'s `.rows`/`.columns` are now fully
retired into it: the adoption wave later the same day converted nine families in
parallel, taking `display: flex` from 117 rules to 59 and `gap:` from 153 to 113.
`routing.rs`'s outer stacking wrapper went with them; the matrix itself is
untouched, matching §7.
§5's ranked list is mostly done: `EntityTable` covers every table but `inspector`'s
`.data-table` sibling; `FilterBar` and `Banner` cover every site named; §5.6–5.9's
small fixes landed too. §5.7's `clickable`-span audit is finished — see the
section for what each site became and the one that was left. §§9-11 were added later, after the standing-choice wave, the strip
width work and a review of what their CSS had introduced; each says what it
found rather than proposing anything. Built from a
full inventory of `crates/web/src` (120 files, 67k lines) and `crates/web/style` (39
SCSS files, 8.6k lines), cross-checked against `AGENTS.md`'s existing frontend
conventions and current git history at the time of writing. Every claim below
carries a file:line citation — verify before acting on any of them, the way you
would any other memory of this codebase; the ones in §§3–6 describe what motivated
the landed change, not necessarily today's exact line numbers.

The request this answers: find what's already a real component, find what's a
one-off pretending not to be, and propose `<row>`/`<column>` as the central layout
primitive with a small, consistent gap vocabulary. What follows does that, but the
single most important finding is that **the name `<row>` is already taken by
something unrelated** — see §3 before reading §4, or the rest reads as if it
contradicts itself.

## Contents
1. [Taxonomy — what already exists](#1-taxonomy--what-already-exists)
2. [The case for unification, quantified](#2-the-case-for-unification-quantified)
3. [`<row>` already means something else](#3-row-already-means-something-else)
4. [Proposal: `<row>` and `<column>`](#4-proposal-row-and-column)
5. [Consolidation targets, ranked](#5-consolidation-targets-ranked)
6. [The toggle/switch family: finish what's started](#6-the-toggleswitch-family-finish-whats-started)
7. [What stays custom, on purpose](#7-what-stays-custom-on-purpose)
8. [Sequencing](#8-sequencing)
9. [Standing choices: the answers on the page](#9-standing-choices-the-answers-on-the-page)
10. [Grips: dividers that are dragged](#10-grips-dividers-that-are-dragged)
11. [Measurements the Rust knows and the stylesheet needs](#11-measurements-the-rust-knows-and-the-stylesheet-needs)
12. [Presses grouped in a context menu](#12-presses-grouped-in-a-context-menu)

---

## 1. Taxonomy — what already exists

The house vocabulary is **custom elements backed by Rust builders**, not CSS
classes on `<div>` — `<toggle>`, `<menu-item>`, `<icon name="…">`, `<flag
code="…">` are all real elements with attribute-selector CSS
(`AGENTS.md:1540`). Anything proposed below should keep that shape, not
regress to class-driven `<div>` soup.

**Tier 0 — behavior, not markup.** `ui::pressable` (`ui/pressable.rs`, 45
lines) supplies keyboard activation and `aria-*` handling shared by every
pressable thing below. Not a component; the thing components are built from.

**Tier 1 — interactive atoms.**
| Component | File | Call sites | Emits |
|---|---|---|---|
| `Toggle` | `components/toggle.rs` (76) | 39 / 14 files | `<toggle>` |
| `InlineToggle` | `components/inline_toggle.rs` | 15 / 6 files | `<inline-toggle>` |
| `PressReadout` | `components/readout.rs` | 3 / 3 files | `<readout>` |
| `Switch` | `components/switch.rs` (82) | 7 / 5 files | `Toggle` + `.form-switch*` |
| `MenuItem` | `ui/menu_item.rs` (79) | 52 | `<menu-item>` |
| `Block` / `row()` | `components/block.rs` (189) | `Block::new` ×36 / 7 files | `<block>`, `<row>` |

**`InlineToggle` more than doubled** when §5.7's audit converted the toolbar's
icon presses onto it, and it grew an `expanded` prop with them: a press that
opens a menu says `aria-expanded` and `aria-haspopup`, not `aria-pressed`.
`PressReadout` is new and is the other half of that audit — see §5.7 and §6.

**Tier 2 — composite / overlay.** `Select<T>`/`Choice<T>` (`components/select.rs`,
288 lines, 21 sites) — a button that opens a `ContextMenu` of `MenuItem`s.
`ContextMenu` (`ui/context_menu.rs`, 306 lines, 30 direct sites) and `Confirm`
(`components/confirm.rs`, 50 lines, 15 sites, a thin `ContextMenu`+`MenuItem`
wrapper). `Help`/`Mistake`/`Conflict` (`ui/help.rs`, 201 lines; `Help` alone has
50 sites) — the tooltip family. `popover::place` (`ui/popover.rs`, 61 lines) is
the positioning primitive underneath both menus and help bubbles.

**Tier 3 — form atoms.** `form::setting`/`chooser`/`chooser_with`
(`components/form.rs`, 83 lines) build a labeled `.form-field` row.
`TextInput` (104 lines, 6 sites), `NumberField<T>`/`Number<T>` (8 sites, the
descriptor also being what `Select`'s `custom` takes),
`ColorSelect` (239 lines, 7 sites), `Swatch` (28 lines, 6 sites), `Note` (29
lines, 31 sites, renders `.form-hint`).

**Tier 4 — domain controls, rightly shared.** `Channel` (name band, 7 sites),
`Meter`/`LineMeter`/`PeakReadout` (969 lines, used from strip, matrix and
toolbar), `Rotary` (507 lines, 5 sites), `Slider` (981 lines, 5 sites). These
are audio-console controls, not generic UI — correctly their own thing.

**Tier 5 — structural shells.** `WindowManager` (`ui/window/*`, 7,252 lines
across 6 files) is the docking/tabbing shell every window renders inside.
`Toolbar` (`components/toolbar.rs`, 1,184 lines) is a singleton, composed
from the above but not itself reused.

**Deliberately not componentized.** `<icon name="…">` (172 raw uses) and
`<flag code="…">` — attribute-selector elements by design, per
`AGENTS.md:1540`; wrapping them in a Rust builder would be a regression, not
an improvement.

**Added to the vocabulary since.** `<strip-grip>` (§10, the strip's resize
edge) and `menu.page-menu` (§9, the popover `<menu>` with its popover-ness
undone). Both are elements rather than `<div class="…">`, and `page-menu` is a
class on an existing element precisely because a class outranks the bare `menu`
type selector — which is what lets the standing rules win without
`!important`.

**The gap.** There is no shared table/grid component. `.data-table` and
`.entity-table` (`_data_table.scss`, `_entity_table.scss`) are elaborate,
well-designed CSS-Grid systems with a real vocabulary (`.entity-row`,
`.entity-name`, `.entity-cell`, `.entity-actions`, `.entity-ghost`,
`.entity-empty`, …) — but **no Rust builder emits them**. Every view
hand-writes the wrapper. Same story for the filter-bar pattern
("narrowed to one thing, with a clear button") and for banners. These are
the real gaps — §5 ranks them.

**Rightly bespoke.** The routing matrix (`components/routing.rs`, 3,398
lines) is a real CSS Grid with computed `grid-template-columns`, not a
flexbox stack — a `<row>`/`<column>` primitive wouldn't help its mechanics and
shouldn't try. The channel strip (`components/strip.rs`, 2,641 lines) is
already the model to imitate elsewhere: a bespoke shell (`<strip>`) built
from shared atoms (`row()`, `MenuItem`, `Rotary`, `Slider`, `Meter`,
`Channel`) rather than either full custom or full generic. `LinkToggle`
(`components/link_toggle.rs`, 51 lines) is the matrix's connection cell,
`div.link-toggle` — see §7, it stays separate on purpose.

---

## 2. The case for unification, quantified

The instinct that "over half the CSS could collapse into common abstractions"
is checkable, not just a feeling — here's the check.

**`gap:` is declared ~152 times across 39 SCSS files**, and it clusters hard:

```
34×  gap: $padding        ┐
34×  gap: $text-gap-sm    ├─ 61% of all gap declarations
25×  gap: $padding-sm     ┘
15×  gap: $text-gap
 9×  gap: $text-gap-xs
 8×  gap: $padding-xs
 3×  gap: 0 / $padding-xxs / $padding-xl   (×3 each)
 …   long tail, two-value shorthands, row-gap/column-gap variants
```

Two families are visible here, and a `<row>`/`<column>` proposal should only
claim one of them: `$padding-*` (px, 1/2/4/6/10/14) is **structural** gap
between block-level children; `$text-gap-*` (em, 0.125/0.25/0.5) is
**inline** gap between an icon and the word next to it, scaled to that
element's own font size. Conflating them would be a real mistake — see the
`.gap-` proposal in §4.

**`display: flex` appears 117 times**; 53 of those set `flex-direction:
column` explicitly and 32 set `row` explicitly (the rest default to flex's
own row). Every one of those 117 rules is a hand-written, independent
declaration — there is no shared mechanism holding them consistent today,
only convention and copy-paste. `menu-group {}` (`_context_menu.scss:62`),
`<strip>` (`_mix.scss:68`), `.form-field` and dozens of others each spell out
their own `display: flex; flex-direction: …; gap: …` from scratch. The
consistency that exists, exists by discipline, not by structure — which is
exactly the failure mode a shared primitive fixes.

That data supports "over half," but supports it as **"most declared gaps
already agree on a value that a shared primitive could default to,"** not as
"most flex rules are interchangeable" — plenty of the 117 carry other
responsibilities (fixed widths, box-shadow dividers, grid, alignment) that a
generic `<row>`/`<column>` correctly should not try to absorb. §4 is scoped
accordingly.

**Duplication beyond layout**, all with concrete sites (detailed in §5):
`form::setting()` is called 7 times; raw `class="form-field"` divs appear
**55 times** across 10 files. A "narrowed to one thing, clear the filter"
bar is independently hand-written **4 times** (`mix.rs`, `controllers.rs`,
`midi_mappings.rs`, `midi_monitor.rs`), plus a structurally different fifth
version inside the routing matrix. The filter-clear button itself is
copy-pasted **5 times**. The `.entity-table` wrapper is hand-rolled at **7+**
call sites with no builder behind it at all.

---

## 3. `<row>` already means something else

This is the finding that has to land before anything else here makes sense.

A bare `<row>` element already exists and is already styled
(`_controls.scss:24-67`):

```scss
row {
    display: flex;
    flex-direction: row;

    > block, > .rotary { flex: 1 1 0; min-width: 0; }
    > block:not(:last-child)  { border-top-right-radius: 0; border-bottom-right-radius: 0; }
    > block:not(:first-child) { border-top-left-radius: 0;  border-bottom-left-radius: 0; }
    > block:not(:first-child):not(:last-child) { box-shadow: inset 0 $ring-width 0 0 var(--block-edge), … }
    // + two more box-shadow variants for the first/last child
}

row:has(> block.fill) { @include row-fitted; }
```

**It has no `gap`.** Its entire job is fusing a run of `<block>` elements
into one visual unit — shared edges, corner radius only on the outer
corners, a hairline divider drawn with `box-shadow` between segments. That
is the *opposite* of a gap-based layout primitive: it exists specifically so
there is **no** space between children. `block::row()` (`block.rs:163`) is
this element's only producer, and it is typed to match —
`impl IntoIterator<Item = Block>` — it cannot hold arbitrary content today
even if you wanted it to.

Meanwhile the codebase already has a second, more general implementation of
exactly this "fuse these into one visual unit" idea:
`@mixin segmented($vertical: false)` (`_mixins.scss:222`), applied via
`.segmented`/`.segmented-column` (`style.scss:273-278`) to arbitrary
children — buttons, text inputs, whatever — in six different files
(`_context_menu.scss`, `_logs.scss`, `_surface.scss`, `_plugins.scss`,
`_mix.scss`, `style.scss`). **`<row>`'s CSS and `.segmented`'s mixin are two
names for the same idea**, and `.segmented` is already the more general,
already-vertical-capable one.

So: reusing the name `<row>` for a gap-based generic layout primitive, as
asked for, would either silently break every fused block-group (`Block::new`
× 36 call sites) the moment its CSS picked up a `gap`, or require a second,
confusingly-named element. Neither is good. The fix nets out ahead rather
than behind:

1. Retire the bespoke `row {}` / `row:has(> block.fill)` rules in
   `_controls.scss`. Express the same fused-block behavior through
   `.segmented` (extending the mixin with the box-shadow-divider and
   `.fill`-aware sizing behavior `row-fitted` currently provides, since
   `.segmented` doesn't yet have those) — this collapses two
   implementations of one idea into one.
2. Rename `block.rs`'s `row()`/`row_of()` to name what it actually is —
   `blocks()`/`segmented_blocks()` is honest; keep it `pub(crate)` and
   keep its 36 call sites working via a straight rename, not a redesign.
3. `<row>` and `<column>` are now free, and mean only what §4 proposes.

Blast radius: `block.rs`'s producer functions plus 3 direct `<row>` uses in
markup (per the component inventory) — all routed through one file, not a
sweep across the tree.

---

## 4. Proposal: `<row>` and `<column>`

Two new elements, one Rust module, a default gap, and a handful of
modifiers — matching the scope of the ask exactly.

**Implemented as `<row>`/`<column>`, not `<row>`/`<col>` as first drafted here.**
`<col>` is HTML's void table-column element — Yew's `html!` refuses it outright
("the tag `<col>` is a void element and cannot have children"). The Rust
functions keep the names `col()`/`col_with()` below; only the emitted element
differs.

```rust
// crates/web/src/components/layout.rs

pub(crate) fn row(children: impl IntoIterator<Item = Html>) -> Html {
    row_with(Classes::new(), children)
}

pub(crate) fn row_with(class: impl Into<Classes>, children: impl IntoIterator<Item = Html>) -> Html {
    html! { <row class={class.into()}>{ for children }</row> }
}

pub(crate) fn col(children: impl IntoIterator<Item = Html>) -> Html {
    col_with(Classes::new(), children)
}

pub(crate) fn col_with(class: impl Into<Classes>, children: impl IntoIterator<Item = Html>) -> Html {
    html! { <column class={class.into()}>{ for children }</column> }
}
```

```scss
// _layout.scss

row, column {
    display: flex;
    gap: $padding;      // the unmarked, most common value — 34 of ~152 sites already agree
    min-width: 0;
}

row { flex-direction: row; }
column { flex-direction: column; }

row.gap-sm, column.gap-sm { gap: $padding-sm; }   // second most common value (25 sites)
row.gap-lg, column.gap-lg { gap: $padding-lg; }
row.gap-none, column.gap-none { gap: 0; }
row.wrap { flex-wrap: wrap; }
```

That's the "handful of classes": `.gap-sm`, `.gap-lg`, `.gap-none`, `.wrap`.
Deliberately excludes `$padding-xxs`/`$padding-xs`/`$padding-xl` — those
account for a much smaller share of sites (8 + 3 + 3) and are better left as
genuine one-off exceptions (scoped override CSS at the call site) than
promoted into the shared vocabulary; a "handful" stops being one past four
or five entries. `.fill` already exists and already means "grow along the
parent's main axis" (`AGENTS.md:2029`) — it composes with `<row>`/`<column>`
unchanged, no new work needed there.

**A near-duplicate already existed and needs retiring into this**:
`_flow.scss`'s `.rows`/`.columns` classes (`display: flex; gap: $padding`,
with `.columns` also setting `align-items: center`) do almost exactly this
job already, at 22 call sites across 9 files — missed by the original
inventory in §1. `align-items: center` isn't folded into bare `<row>`'s
default (safer to keep `stretch` as the default and let something explicit
opt in) — the retirement adds a `.center` modifier for the sites that need
it. Not yet done; see §8.

**Left open, on purpose:** whether `$text-gap-*` (the em-based, inline
icon+word family — 58 combined sites) gets a `<row>` modifier
(e.g. `.gap-text`) or stays local to the components that need it. Those
values scale with the *component's* font size, not the page, and are often
already inside a component with its own sizing contract (a `<toggle>`, a
`<menu-item>`) rather than a page-layout concern. Recommend leaving this
alone in the first pass and revisiting only if a real duplicate emerges —
don't solve a problem the data doesn't show yet.

**Adoption ran as one wave, and the vocabulary above is closed.** This section
first said adoption would be incremental rather than a sweep; in the event the
sweep happened, nine families in parallel on 2026-09-03, and 58 of the 117
`display: flex` rules went. What that settled, for anyone extending this: a gap
outside the four modifiers — `$padding-xxs`, or any of the em-based
`$text-gap-*` family — stays a *scoped override on the element's own class*,
which outranks the bare `row {}` it sits on. That pattern is what let sites the
first, more cautious pass had declined convert cleanly, and it is why the
vocabulary did not need a fifth or sixth gap modifier. The sites that remain
bespoke are listed in §7, plus grid layouts, single-child `@include center`,
`.segmented`'s fused edges, and any class written onto two different elements
(`.tab` keeps its own flex because `settings.rs` puts it on a real `<button>`).
`<strip>`'s inner stacks, named here as the
obvious early adopter, went in the wave; the `<strip>` shell itself stays
bespoke per §7, as does `menu-group`, whose own semantics the wave confirmed
rather than overrode.

---

## 5. Consolidation targets, ranked

Ranked by (impact × how mechanical the fix is), highest first. Each entry:
what exists today, what it costs, what to build, what it replaces.

### 5.1 `form::setting()` adoption — biggest ratio, lowest risk
`components/form.rs`'s builder is called **7 times**; raw `class="form-field"`
divs appear **55 times** across `dsp.rs`, `mix_settings.rs`, `config.rs`,
`session_config.rs`, `inspector.rs`, `midi_mapping_config.rs`,
`midi_monitor.rs`, `surface_settings.rs`, `settings.rs`. Note before touching
any of these: `.form-field` is `display: contents` (`_input.scss:163`) — it
is *not* its own flex/grid box, its children become direct grid items of the
parent `.form`'s two-column grid (`_input.scss:167-181`). This is a
deliberate, working mechanism — the fix here is Rust-level (route these 55
sites through the existing builder for a single source of truth on the
label/control pairing), **not** a layout replacement, and definitely not a
`<row>`/`<column>` candidate. Mechanical, file-by-file, low risk.

### 5.2 FilterBar — new component, 4 duplicate implementations
"Narrowed to one thing, with a clear button" is hand-built independently at
`mix.rs:586-617`, `controllers.rs:549-576`, `midi_mappings.rs:561-589`, and
`midi_monitor.rs` (via the shared `filter-bar-line` class, but each with its
own surrounding markup) — plus a fifth, structurally different version
inside the routing matrix (`routing.rs:2626-2820`, its own
`.matrix-filter-group`/`.matrix-filter-set`). The first four already
converged on the same CSS vocabulary (`filter-bar-line`, `.phrase`,
`.entity-tag`, `.actions` — the last two introduced this session,
`c83983f5`, and barely adopted yet) — they just don't share a builder. A
`FilterBar` component (label text, active filter chip(s), clear callback)
would collapse four call sites into one; leave the matrix's version alone,
it's shaped differently for a real reason (per-axis-kind filtering, not a
single active filter).

### 5.3 Filter-clear button — copy-pasted 5 times
`&lt;button class="btn" title="…" onclick=…&gt;&lt;icon name="backspace"/&gt;&lt;/button&gt;`
(or its `window-btn` span twin) at `controllers.rs:568-576`,
`midi_mappings.rs:581-589`, `mix.rs:606-614`, `routing.rs` (via
`matrix-filter-act`), `ui/window/render.rs:672-683`. Falls out for free once
5.2 lands (it's the clear button *inside* the filter bar in 4 of 5 cases).

### 5.4 `EntityTable` builder — biggest structural win, moderate risk
**Landed, and the row's shape changed with it.** `.entity-row` was
`display: contents`, which aligns cells and leaves nothing to paint: no rule
between rows, no hover, and a row gap (4px) *smaller* than the column gap
(6px), so the cells grouped into columns rather than rows. It is now a real
element spanning the grid and taking its columns back with
`grid-template-columns: subgrid` — the same shape the reorder rows always had.
A table inside a `.form.narrow` drops to one column with it. The proposal as
written follows.

`.entity-table`/`.entity-row`/`.entity-actions`/`.entity-ghost`/`.entity-empty`
(`_entity_table.scss`) is a real, well-designed CSS-Grid vocabulary with
**no Rust builder behind it** — every view hand-writes the wrapper:
`controllers.rs:584-623` (two near-identical blocks), `midi_mappings.rs:599-628`
(two more), `settings.rs:1673-2295` (two more), `raw.rs:254`. `.data-table`'s
sibling pattern is the same story in `inspector.rs:268-590`. Proposed shape:
a builder taking column definitions, row data, a test-id, empty-state text,
and an optional ghost-add slot. **Risk**: `data-test` attributes on these
tables are read by e2e (`AGENTS.md` warns generally that a mechanical
audit can't see selector/key confusion, §2576) — any extraction must
preserve every existing `data-test` value exactly, not regenerate them.
Highest payoff here, but budget real review time, not a mechanical pass.

### 5.5 Window-button spans → `InlineToggle`
`ui/window/render.rs` hand-writes the same
`&lt;span class="window-btn" title=… data-test=… onclick=…&gt;&lt;icon
name=…/&gt;&lt;/span&gt;` shape **10+ times** — close (`:355-363`), restore-layout
(`:368-376`), float (`:412-417`), maximize (`:418-430`, **carries real
pressed state via `ui.maximized.then_some("active")` and is not yet
converted**), plus four private helpers (`inspector_button`, `raw_button`,
`clear_filter`, routing-open, `:640-728`) — none of these carry `tabindex`,
`onkeydown`, or a `role`, all of which `InlineToggle`/`MenuItem` exist
specifically to supply. The file already has the converted shape sitting
right next to the unconverted one — `:820-836` and `:859-867` already use
`&lt;InlineToggle class="window-btn" pressed={editing}&gt;`. **This is not new
scope** — it's the third bullet of TODO.md's *already-open* item ("The
titlebar's clickable spans" — `window-float`, `window-maximize`,
`config-remove`), filed 2026-09-03, unchecked. Do this as part of that item,
not as a separate effort — see §8.

### 5.6 `ColorSelect` / `TextInput` reset-button duplication — done
`text_input.rs` and what was `color_input.rs` independently built the identical
`.segmented` + `backspace`-icon reset button, and `text_input.rs`'s own doc
comment named the duplication in prose without fixing it. Both now call
`reset_button` (`components/reset_button.rs`); the colour half moved with the
rest of `ColorInput` into `ColorSelect`.

### 5.7 Ad hoc `clickable` spans — done
`class="… clickable"` reimplemented what `Block`/`Toggle`/`MenuItem` already
provide, at 14 distinct sites (`transport.rs`, `meter.rs`, `channel.rs`,
`clock.rs`, `dcas.rs` ×2, `config.rs`, `tracks/transport.rs`,
`session_selector.rs`, `toolbar.rs` ×3, `strip.rs`, `language_selector.rs`).
Never one mechanical fix; audited individually, and this is where each landed.

**Two shapes accounted for most of them, and each got a component.**

- **A readout you press** — the gain and the peak sit in one column on every
  strip, and the transport clock is a third. All three spelled `clickable`,
  `role="button"`, `tabindex="0"` and `onkeydown={press()}` out separately, which
  is a press's whole accessibility story written from memory three times.
  `PressReadout` (`components/readout.rs`) is the element they already were, made
  pressable — a specialization in the way `Switch` is one, not a fourth
  primitive.
- **An icon in the toolbar that opens a menu** — the windows button and the
  error triangle. Both are now `InlineToggle`, which grew an `expanded` prop:
  a press that opens a menu says `aria-expanded` and `aria-haspopup`, not
  `aria-pressed`. `.toolbar-glyph` keeps them at the 1.1em every other glyph in
  that row is, so the bar is pixel-identical.

`clock.rs`'s toolbar clock is the third of that second shape and carries a word
beside its glyph, so it took a `.toolbar-press` rather than `.toolbar-glyph`:
same height, no square, and the row's own gap back.

**What was left, and why.** `channel.rs`, `layout_editor.rs` and `choice_bar.rs`
already hold the protocol *inside a component*, behind a prop — that is the
pattern done right, not a finding. Nothing else writes `clickable` as a press's
whole accessibility story.

### 5.8 `dcas.rs` assignment rows → `MenuItem`
`components/dcas.rs:91,170` hand-build a pressable row
(`classes!("assign-row", "clickable", is_assigned.then_some("active"))`)
duplicating `MenuItem`'s active/press semantics outside the menu system.
Small, contained.

### 5.9 `.banner.banner-warning.form-wide` — trivial
Repeated verbatim twice in one file, `settings.rs:1652-1666`. A one-function
`Banner` helper ends it.

---

## 6. The toggle/switch family: finish what's started

Not new scope — this documents where a large, currently in-flight effort
already stands, so the rest of this proposal doesn't collide with it or
re-litigate decisions already made.

The hierarchy is already clean and should **stay a three-way split**, not
get flattened:

- **`Toggle`** (`toggle.rs`) — the form control. A press that says whether
  something is on, styled with the form control's box (height, padding,
  border). `<toggle>`.
- **`InlineToggle`** (`inline_toggle.rs`, introduced this session, `b7e55f50`)
  — the same `press`/`said` behavior from `ui::pressable`, on an element the
  form rules never touch, for icon-only presses standing outside a form
  (matrix corners, window titlebars). `<inline-toggle>`. Its own doc
  comment explains why it's a different *element* rather than a class
  override: undoing `Toggle`'s form skin property-by-property (min-height
  especially) doesn't fully work, so it uses an element the skin never
  claims in the first place.
- **`Switch`** (`switch.rs`) — not a third element, a labeled specialization
  that renders `<Toggle class="form-switch…">`. The pattern to keep
  building on when a *new* semantic variant is needed, rather than a new
  primitive.
- **`PressReadout`** (`readout.rs`, added by §5.7's audit) — the same shape as
  `Switch` and for the same reason: not a fourth element, but the `<readout>`
  the strip and the transport already draw, made pressable. The gain, the peak
  and the transport clock were each spelling `clickable`, `role="button"`,
  `tabindex="0"` and `onkeydown={press()}` out for themselves.
- **`LinkToggle`** stays **outside** this family entirely — see §7.

**One open decision the two most recent toggle commits leave unresolved**:
`0b1d3573` solved "a toggle standing outside a form" by adding a
`toggle.toolbar-item` modifier class that strips the form skin
(`min-height: 0; padding: 0; border: 0; background: none;`); `b7e55f50`,
landing right after, solved the *same* problem for the matrix by
introducing `InlineToggle` as a new element instead. Both are live in the
tree today. Recommend picking one going forward — `InlineToggle` is the
more principled fix per its own doc comment (undoing a skin never fully
undoes it) — and converting `.toolbar-item` toggles to `InlineToggle` where
they carry pressed state, rather than leaving both patterns as equally
valid going forward.

**TODO.md already has an open, unchecked item covering exactly this
territory** ("The form toggle is `<toggle>`, and the audit of every
`<button>` says where it is not," filed 2026-09-03, all four boxes
unchecked): the bar idiom needing an `AGENTS.md` line, one-of-N strips
becoming `Select` menus (settings tabs, help rail, dsp span chips, jitter
depths, transport tool picker), the titlebar spans (= §5.5 above), and
`ControllerName`'s press. Treat that item as this proposal's toggle-family
work item — don't duplicate it as new scope, and sequence around it (§8).

**Do not fold `LinkToggle` into `Toggle`/`InlineToggle`** despite the name
similarity — `AGENTS.md:1452` is explicit that they're unrelated (`LinkToggle`
held the `Toggle` name until the form control needed it), its 4-state
icon logic (`on by-rule` / `on` / `unadopted` / `off`) doesn't map onto a
pressed/unpressed boolean, and its class is pinned by roughly ten e2e
selectors in `routing.rs`. Confirmed independently in this pass — this is a
real constraint, not folklore.

**`.entity-tag`/`.phrase`/`.actions`** (introduced `c83983f5`, 1-2 uses each
today) are the intended replacement vocabulary for the many bespoke
`-bar`/`-chip`/`-filter` wrapper classes found in §5.2 — young and
barely proven, but the right direction to extend rather than compete with.

---

## 7. What stays custom, on purpose

Naming these explicitly so they don't get "unified" by accident later.

- **The routing matrix's grid** (`routing.rs`) — a real CSS Grid with a
  computed `grid-template-columns`, one `<section class="matrix-row">` per
  line via grid auto-placement. Not flexbox, not a `<row>`/`<column>`
  candidate. Per `AGENTS.md:3460`, the matrix and the patchbay are
  deliberately kept styled identically to each other — that constraint
  matters more here than generic reuse with the rest of the app.
- **`LinkToggle`** — the matrix's connection cell. Different state model
  (4-state, not boolean), ~10 e2e selectors pinned to its class. See §6.
- **The strip's chain rail** (`<chain-slot>`/`<chain-drop>`, `strip.rs`'s
  `chain_rail`) — the one sub-region of the strip with no shared abstraction,
  and genuinely unique: nothing else in the app renders an insertable rail of
  plugin slots. The slots and their drop targets stay bespoke. **The wave did
  take the rail's outer `<chain>` element**, which was a plain stack and is now
  `<column class="chain">` — genericizing the container, not the rail. That
  moved a type selector to a class one in both directions: `_mix.scss`'s
  `chain.adding` became `.chain.adding`, and so did the five e2e files that
  named the bare tag (`dynamics`, `eq`, `keys` — then `sidechain` —, `surface`,
  `routing`). The fader-side cue is shared: pre-fader slots and visible insertion
  gaps have a red tint; post-fader ones have a green tint. `pre-fader-tint` and
  `post-fader-tint` in `crates/web/style/_mixins.scss` also style the matrix's
  `run-band.effect`, using `$fader-tint` (22%) normally and `$fader-tint-keen`
  (44%) for hover or active insertion targets. Reuse these mixins to keep the
  cue consistent. The tooltip and screen-reader explanation comes from the
  shared `crates/web/locales/en-US.ftl` strings `strip-chain-before-fader`
  (“runs before the fader (red tint)”) and `strip-chain-after-fader` (“runs
  after the fader (green tint)”). Strip slots and matrix effect bands use them
  in engaged/bypassed `title` tooltips with the effect name and action;
  insertion gaps use them in `fx-add-here` while adding.
- **The piano roll** (`components/piano_roll.rs`, `components/tracks/notes.rs`,
  added 2026-09-05) — absolutely positioned rows and notes inside a take,
  velocity carried as a `--velocity` custom property, which the note's opacity
  is computed from and which the velocity lane beneath draws as a stem. It is
  the third dense interactive drawing beside the waveform and the
  analyzer and it is bespoke for the same reason they are: its geometry is two
  zooms, one of which belongs to the timeline and one to the lane. Nothing
  generic helps, and `AGENTS.md`'s "A view is called far more often than it is
  written" is the constraint that shapes it.
- **`Meter`/`Rotary`/`Slider`** — audio-console controls, already correctly
  shared across strip/matrix/toolbar as domain components, not candidates
  for further genericization into page-layout primitives.
- **The strip shell itself** (`<strip>`) — bespoke on purpose, but already
  built from shared atoms (`row()`, `MenuItem` via the local `MenuRow`
  wrapper, `Rotary`, `Slider`, `Meter`, `Channel`). This is the pattern
  every other bespoke shell in this proposal should match: custom
  container, shared insides — not a fully generic shell, and not fully
  bespoke insides either.

---

## 8. Sequencing

The area this proposal touches most (`components/*`, `ui/window/*`,
`style/*.scss`) is also the area with the heaviest git churn right now — the
button→toggle conversion sweep has touched `routing.rs`, `mix.rs`,
`ui/window/render.rs`, `settings.rs`, and `_input.scss`/`_matrix.scss`/
`_window.scss` within the last day, with one item (§6) still open and
unchecked in `TODO.md`. Recommended order:

1. **§3's `<row>` rename** (retire the bespoke fused-block CSS in favor of
   `.segmented`, free the element names) — small, contained to `block.rs`
   + `_controls.scss`, and everything else here depends on the names being
   free first.
2. **§4's `<row>`/`<column>` introduction** — new code, additive, no existing
   markup required to change yet.
3. **§5.1 (`form::setting` adoption) and §5.6 (reset-button dedup)** — pure
   mechanical wins, no e2e selector risk, can run in parallel with 1-2.
4. **§6 (finish the open toggle TODO item, including §5.5's window-btn
   sweep)** — this is already in flight; join it rather than racing it.
5. **§5.2-5.3 (FilterBar) and §5.9 (Banner)** — new components, moderate
   number of call sites to migrate, no e2e risk beyond re-verifying the
   `data-test` attributes carry over unchanged.
6. **§5.4 (`EntityTable`)** last — highest payoff, highest care needed
   around preserving exact `data-test` values across 7+ call sites.

Throughout: this is a shared checkout with other active sessions (`git log`
shows continuous same-day activity) — check who's active in the hot files
before starting each phase, the way this proposal itself was researched
around that.

---

## 9. Standing choices: the answers on the page

Added after §§1–8, and landed with the section: `Select<T>` was the only way to
ask a question, and it puts every answer behind a `ContextMenu`. That is the
right shape for a question with a lot of answers, or one asked rarely — but it
was also being used for two answers on a row the hand is already in, and for a
window's own list of pages, where the menu is a press between the reader and
something that had room to be visible the whole time.

**The abstraction is `Choice<T>`, and it now has three faces.** `Choice`
(`components/select.rs`) already carried everything an answer is — value,
label, glyph, `key` (what a test presses it by), `hint` — and `choices()`
already built the run of `MenuItem` rows from it. Nothing about that is
menu-specific, so the two new components take the same `Vec<Choice<T>>` and
the same `onchange`, and differ only in where the answers stand:

| Component | File | Answers live | Use for |
|---|---|---|---|
| `Select<T>` | `components/select.rs` | behind a button, in a `ContextMenu` | many answers, or a question asked rarely |
| `PageMenu<T>` | `components/page_menu.rs` | in a `<menu class="page-menu">` beside the content, **or** behind a button when there is no room | a window's own list of pages |
| `ChoiceBar<T>` | `components/choice_bar.rs` | on the row, as a `block_row` of `<block class="choice">` | a short settled run switched between: a mode, a tool, a view |

**And one face that is not an answer at all.** A set that is only *nearly*
closed - a range, a buffer size, a rate, a grid spacing - takes `Select`'s
`custom`, which is a `components::Number<T>`: the range a typed number is held
to, the unit it reads in, and what the number means as a value. It draws as a
field under the answers, named after the picker above it (`analyzer-range` gives
`analyzer-range-custom`) exactly as the answers are all `select-option`, and it
commits through the same `onchange` an answer does. `select::include_current`
remains the other half of the pattern: a typed value has to go on the list or
the button that names its answer by looking it up goes blank.

### What makes this one concept rather than three components

Three things are deliberately identical across all of them, and each is load-bearing:

1. **The answer is the same element to a test.** Every answer, in every face,
   is `data-test="select-option"` carrying `data-choice={Choice::key}`. A test
   presses a tool on the tracks row exactly as it presses a page of the
   settings, and `TestDriver::choose` works against all three: it presses the
   answer directly, and opens the button first only where the answer is not
   already on the page. `TestDriver::open_choices` is the same rule for a test
   that wants to *read* what is on offer.
2. **The picker names where it is.** `PageMenu` puts `data-choice` for the
   current page on the standing `<menu>` as well as on the folded button, so
   `[data-test='settings-tab'][data-choice='audio']` says "the settings are
   open at the audio page" whatever the width. Without that, every width change
   is a silent break in a selector that reads correct.
3. **Width decides the face, not the caller.** `PageMenu` takes `standing:
   bool` and nothing else about layout; the window measures itself and says.
   `Settings` measures `.settings-window` through `SizeWatch` and
   `ui::size::use_width` does the same for `Help`, which is a function
   component. Both thresholds are named constants beside the component that
   owns them (`STANDING_ABOVE`), because they are answers about *readability at
   a width*, not magic numbers.

### Where the folded/standing pair is used

`Settings` and `Help` are the two windows with a list of their own pages, and
both now stand it open when there is room:

- `.settings-window` is a grid of two named areas (`pages`, `page`) stacked
  when folded and side by side under `.standing` (`_settings.scss`).
- `.help-content` is a `<row>` that becomes a column under `.folded`
  (`_help.scss`); the nav column already existed, and the rail inside it is
  what changed.

`menu.page-menu` is the popover `<menu>` with its popover-ness undone —
`position: static`, `visibility: visible`, no lift, a sunken ground and a ring.
It is a class rather than a new element on purpose: a class outranks the bare
`menu` type selector, so the standing rules win without `!important` and
without touching the popover's own.

### One concept, two words, and why

`Settings` marks the wide state (`.settings-window.standing`) and `Help` marks
the narrow one (`.help-content.folded`). That reads as an inconsistency and is
not one: each marks whichever state is the **exception for that window**. A
settings window lives in a side dock and is usually folded; a help panel is a
`min(58rem, 100%)` overlay and is usually standing. The class is the deviation,
so the common case needs no class and no negation selector — which is the same
reason `_flow.scss`'s reverse guard was taken out rather than multiplied.

If you add a third window with a page list, mark whichever state is unusual
*for it*, and do not reach for a negation to make the word match its
neighbours.

### The trap this introduces

**A bare `[data-test='select-option']` selector is no longer "a menu is open".**
Two tests were written against exactly that reading and both broke: `settings`
counts the answers at 0 to say a chooser is shut, and `tracks` did the same for
the grid stops while the tool bar now stands two answers on the same row. The
fix is to say *where* — `menu [data-test='select-option']` for answers that are
in a popover, or scope to the picker (`[data-test='tracks-tools'] …`). Worth
checking before adding a standing face anywhere else: the count is the thing
that silently changes meaning.

### When not to reach for the standing faces

- **A question with more answers than the side can hold.** The rows scroll, but
  a rail that is mostly scrollbar is worse than a button.
- **A question asked once.** A setting chosen at setup and left alone is not
  worth permanent screen. `Select` is still the default; standing is the
  exception you can point at a reason for.
- **Anything with a draft, a field, or an `extra` row.** `Select` grows those
  through `ContextMenu`; the standing faces deliberately do not — an answer
  list that can also hold a form is a menu, and should say so.

---

## 10. Grips: dividers that are dragged

Found while reviewing what §9's wave and the strip-width work had added. There
were **three** implementations of the same thing, each written out in full:

| Rule | File | Divides | Axis |
|---|---|---|---|
| `.seam` | `_controls.scss` | two things stacked in one box (`components/seam.rs`) | horizontal |
| `.window-dock-seam` | `style.scss` | a side dock from the centre | vertical |
| `strip-grip` | `_mix.scss` | a strip from the next one, while editing | vertical |

All three are the same idea: an absolutely-positioned strip of nothing sitting
over a boundary, invisible until a hand is on it, then one 2px dotted line down
its middle at `rgba($light-text-color, 0.4)`, `opacity: 0` → `1` on hover or
while held. Roughly 45 lines of it, three times, differing only in axis, in
which pseudo-element carried the line (`::after` in one, `::before` in two),
and in what "held" was called (`.seam-active`, `.window-dock-seam-active`,
`.active`).

**They are now one `@mixin grip($vertical)`** (`_mixins.scss`). The mixin owns
`position: absolute`, `touch-action: none`, the cursor for its axis, the line,
and the hover. The caller owns three things, because all three genuinely
differ: **where the grip sits** (the insets and the thickness), **its
`z-index`**, and **the selector for being held** — a grip whose held state has
a different name is still the same grip, and forcing one name would have meant
renaming classes that e2e reads.

The horizontal line moved from `::after` to `::before` and gained the 1px
centring offset the vertical ones always had. Both are invisible in use; the
second is a correction, not a change of intent.

**Adding a fourth: include the mixin.** If a grip needs something the mixin
does not give it, that is the signal to widen the mixin rather than to write
the block out again — the three copies existed because each author found the
previous one by accident, if at all.

---

## 11. Measurements the Rust knows and the stylesheet needs

A pattern with no name until now, and there are five of it:

| Property | Set by | Read by |
|---|---|---|
| `--entity-columns` | `EntityTable`'s `columns` prop | `.entity-table`'s `grid-template-columns` |
| `--strip-units` | `strip.rs` from the strip's stored width | `strip`'s `width` and its name-band `clamp()` |
| `--name-len` | `strip.rs`, the length of the name | the same `clamp()` |
| `--pop-left` / `--pop-top` | `ui/popover.rs` after measuring | `menu`'s `left` / `top` |
| `--port-color` | wherever a port is drawn | `@include port-colour` |

**The rule they share**: the stylesheet owns the *rule*, and the Rust supplies
only a *number the stylesheet cannot know*. `--strip-units` is a count; the
stylesheet decides that a unit is 32px and that the name band scales with the
width. That is why none of these is an inline `width:` or `left:` written out
in Rust — a component that writes a finished value has taken the rule with it,
and the stylesheet can no longer change how the thing is drawn.

**Give every one a fallback** (`var(--strip-units, 2)`). A component that has
not measured yet, a demo that builds the element by hand, and a test fixture
all render before the property is set, and a `var()` with no fallback collapses
the whole declaration.

**The cost, stated plainly**: `$strip-unit: 32px` in `_variables.scss` and
`STRIP_UNIT: f64 = 32.0` in `strip.rs` are the same number written twice,
because a drag has to turn a distance in pixels into a count of units and the
Rust cannot read a Sass variable. `$strip-width` is likewise `$strip-unit * 2`
where `api::STRIP_UNITS` is `2`. Nothing checks that the pairs agree. Neither
is generated today, which is the honest state of it: if a third pair appears,
generate them the way `_icons_generated.scss` is generated rather than adding
another.

---

## 12. Presses grouped in a context menu

**A run of presses in a context menu is a glyph bar**, drawn the way the head
of a strip's menu is: `glyph_bar` in `components/strip.rs`. That is a
`<menu-group class="segmented">` of `MenuItem`s, each an `<icon>` alone with
its hint as the `title`, and no word beside it. `menu-group.segmented` in
`_context_menu.scss` shares the width out between them and centres each glyph.

- **No label text.** The glyph says what the press is; the hint says it in
  words on hover and to a screen reader. Every hint stays, including one that
  changes with state ("still recording", "already running").
- **State is lit, not worded.** A press that stands for a state in force (mute,
  shown) is `active`; a press that cannot be undone is `danger`, said in the
  glyph's colour.
- **Unavailable is dimmed, not left out**, so the bar keeps its shape from one
  thing to the next.

`MenuRow::glyph` builds one such press. A row further down the menu that needs
its word (`MenuRow::new`, a `MenuItem` with a label) is a list entry, not part
of a bar.

**Not this:** a `block_row` of labelled `Block`s inside a menu, or a
`menu-group.segmented` of `btn` buttons with words. `Block` is the strip's
own face on the desk, where a row of them stands in for hardware. In a menu,
it reads as a second button style. What did not follow this when it was
written down: the take menu (card 36b94fe0) and the mixer's add-signal menu in
`components/mix.rs`.

**Open, not decided:** the strip menu's own record and polarity runs
(`menu_row_middle`) and the lane menu's mute/solo/arm (`menu_row` in
`components/tracks/lane.rs`) are `Block`s bound to control addresses, the
desk's controls repeated in a menu. Whether those become glyph bars too has not
been asked.
