# Design

Current UI patterns for the Yew frontend. Project policy and architecture live
in the livemix kanban description; usage belongs in the in-app Help. Prefer an
existing component before adding another implementation of the same behavior.

## Placement

The more often something is used, the more visible it is.

- **Heading or body:** only the most frequent interactions. A lane head holds
  mute, solo and arm, and leaves its level to its menu; a player holds its
  transport.
- **Context menu or window toolbar:** less frequent choices, such as where a
  track or the player plays into. A window's own controls stand in its toolbar
  band (`RelatedToolbar`), not in its body.
- **Settings:** everything else, including verbose or rarely changed choices.

An item's context menu is reached by right-click and the menu key; do not add a
per-row menu button for it. Rarely needed detail goes in a tooltip, or in a
`Dialog` opened by a toolbar press and by the item's menu (the Library's
details), rather than in rows that expand or a pane beside the list: a docked
window is too narrow to read it. A dialog that covers the item's row opens the
item's menu from a press in its header, and Escape puts down a menu standing
over a dialog before the dialog itself.

## Layout

Use `<row>` and `<column>` for ordinary horizontal and vertical stacks, or the
builders in `crates/web/src/components/layout.rs`. `<col>` is a void HTML element,
not a container. Both stacks use the house gap and `min-width: 0`.

- `gap-sm`, `gap-lg`, `gap-none`: structural spacing variations.
- `center`: cross-axis alignment; `row.wrap`: wrapping.
- `fill`: grow along the parent's main axis.
- `fixed`: keep its own size on the main axis (a segmented bar in a toolbar); `toggle.packed`: a Toggle sized to stand in a toolbar.
- `.segmented` / `.segmented-column`: fused controls, not spaced stacks.

A window body pads only `$window-gutter`; fills (row tints, fields, bands,
wells) start there. Rows, forms and loose text add `$window-inset` of their
own (`@include inset`, or the `inset` class in markup), so icons and text
stand on one `$icon-column`. A form takes the inset on every side, so its
first row stands as far below the top as its labels stand from the side.
Never pad a page and pull a list back out with
negative margins, and never add a page's own inline padding on top of the
body's. No element reaches into its parent's padding: give the padding to the
children that need it, and centre a thin mark on its point with `translate`.

Above the two stacks, `components/primitives.rs` builds the shared
structures, each a class with modifiers (`_primitives.scss`). Use one before
writing an area's own `*-bar`, `*-head` or `*-actions` class:

| Primitive | What it is | Modifiers |
| --- | --- | --- |
| `ToolBand` (`.tool-band`) | A wrapping run of controls across a window or section: a toolbar band | `chrome`: the window chrome tint with a rule under it (the Tracks bars) |
| `SectionHead` (`.section-head`) | A section's title line: `section-head-title`, an optional `section-head-detail` at the end, then the section's actions | the title takes `fill` when there is no detail (`Expander`) |
| `ActionRow` (`.action-row`) | Presses acting on what stands above them, wrapping when crowded | `overlay`: lies over the end of a hovered row (Library removed) |
| `SelectionBar` (`.selection-bar`) | The band under a list with the picked count and `.btn.bar-action` presses | `inset`: margin in a padded panel (Projects) |
| `.pick-row` | A pressable browsing row that chooses one thing (`pick-row-name`, `pick-row-detail`): the Library's import mode | |
| `Well` (`.well`) | A sunken ground holding a list or a reading | `scroll`: fills its column and scrolls (Logs) |
| `.btn.bar-size` | A press at the bar control height, for bands and path bars | |
| `.btn.btn-danger.bar-action` | A quiet text press whose hover turns danger, in a selection bar or section head | |

A new modifier is added with the markup that first needs it, and with a unit
test of the classes it writes.

Keep exceptional gaps on a scoped class. Structural `$padding-*` spacing and
font-relative `$text-gap-*` icon/text spacing serve different purposes; avoid
expanding the shared vocabulary for a single use.

Keep routing grids, strip shells, plugin rails, waveforms, piano rolls and
analyzers specialized where their geometry requires it. Build their ordinary
controls from shared components. Matrix and patchbay styling should agree.

## Controls and shared structures

| Need | Existing component |
| --- | --- |
| On/off setting in a form | `Switch` (a sliding switch with On/Off beside it) |
| Pressed state in a form | `Toggle` |
| Compact icon press outside a form | `InlineToggle` |
| Pressable value display | `PressReadout` |
| Menu action or confirmation | `MenuItem`, `ContextMenu`, `Confirm` |
| Field, number, color or explanation | `form`, `TextInput`, `NumberField`, `ColorSelect`, `Note` |
| Repeated table, filter or notice | `EntityTable`, `FilterBar`, `Banner` |
| Console control | `Channel`, `Meter`, `Rotary`, `Slider` |
| Mute, solo or arm press | `Block` in a `block-row`; `Block::named` when the body is an abbreviation such as "M" |
| Count on a toolbar press | the `badge` field of `RelatedItem` |
| A strip and a point along it | `RoutePicker` |
| A name and its colour | `NameColour` (the colour tap joined after the name) |
| Actions on selected rows | the `.selection-bar` band under the list |

Use the existing pressable behavior for keyboard activation and ARIA state.
Menu openers expose expanded/has-popup state, not a false pressed state.
`LinkToggle` is a routing cell with multiple connection states; it is not a
boolean form toggle. Keep raw `<icon name="...">` and `<flag code="...">`
elements rather than adding wrappers with no behavior.

## Lists

Two kinds of list, drawn differently because they are used differently.

**Configuration lists** stand in a form and are there to be set up: the
controllers and the MIDI mappings, drawn the way the Strip layout rows already
were. Draw them with `EntityTable` and the `joined-list` class, each row a
`joined-row`. Tables still on the older grid rows move to this as they are
touched:

- A row is joined blocks at the form's sizes: an optional `joined-grip` to
  reorder, one `joined-cell` holding what the row is, then its presses as
  square `joined-press` blocks, which stretch to the row's height.
- The cell reads on one line: the name first (`joined-name`), then its
  details after it (`joined-facts`, one `joined-fact` each) in muted text at
  menu size, separated by middle dots. Never wrap a row onto a second line;
  truncate instead: the fact that may run long is `joined-fact-long`.
- A meter for the row stands at the right end of its cell, not under the row.
- Presses are always visible; this is a view for changing things. Remove is
  the last press and is danger-coloured (`joined-press-danger` with a `danger`
  icon).
- A thing with a colour of its own washes its cell with it (`joined-cell
  coloured`), deepening under the pointer and while the list is narrowed to
  it. The name does not wear its colour as a separate chip.
- A switched-off row dims its name only; the switch says the rest.
- A run of rows under a heading uses a `section-label` heading, with the
  owner's colour dot before its name.
- The add press closes the list: a full-width ghost as tall as the rows it
  adds, saying what it adds (`add_label`: "Add a controller").

**Browsing lists** are for finding and opening things: the Library, Open
project. Their rows are one line at menu size with a soft hover tint, a detail
at the right, and actions quiet until the row is hovered or focused. Selected
rows merge into one tinted block, and actions on them stand in the
`.selection-bar` under the list. The `browse-row` mixin gives a row its hover
(`$row-hover-color`), selected tint and merged selection; a row's own presses
are `.quiet.row-press`. Delete, rename and move are on the row's
context menu, not on per-row buttons.
A browsing list's order is chosen on its column headings (`SortHeader`):
Name, Modified and one measure of the thing (a recording's length, a
project's lanes, a removed file's size), each row showing the last two as
right-aligned `sort-cell`s under them. A press orders by that column, a second
turns it round, and an arrow marks the heading in force; folders stay above
what they hold. A list starts newest modified first and remembers its own
order in this browser. "Modified" goes by when what the thing holds last
changed (audio recorded into a recording, repaired or relinked; a project
saved), never by a rename, a move or when its file changed on the disk. Row
presses that would crowd the columns at the docked width stand over them
while the row is hovered, focused or picked, as Trash's do.

**Expression lists** hold things written as text, such as connection
rules. Each is one line: the expression field fills it, then a count press
saying how much the expression reaches, then the row's presses. The presses
stay transparent until the line is hovered or holds focus: the line lends
them their opacity through a custom property (`--rules-action-opacity`)
rather than a descendant rule. A press stays shown while it says something on
its own: a switched-off rule keeps its switch, and a press a notice asks for
stays visible. What an expression reaches is folded under its line and
opened per line by the count press (`aria-expanded`, `soft-lit` while open).
This is the one place a row expands: the reach is read while writing the
expression, beside it. Notices about the line (a parse error, a refused
link) stay unfolded, one short line each. A line may carry one compact
choice between its field and its count press, such as how a device rule lays
a device over its strip. A list grouped by owner opens each owner with its
owner-wide group: a strip's device rules stand before its per-channel port
rules.

A list narrowed to one thing says so in a `FilterBar`. In a form it is a
full-width primary band like the selection bar, with its clear press quiet at
the end.

## Choices

`Choice<T>` supplies values, labels, glyphs, keys and hints to three views:

- `Select<T>` for longer or infrequently used lists; supports custom fields.
- `ChoiceBar<T>` for a short, frequently switched set with room to stay visible.
- `PageMenu<T>` for window pages, standing or folded according to measured width.

Keep width thresholds with the owning component. Custom numerical values use
`Number<T>` and `select::include_current` so the current value remains visible.
Do not force draft/extra-field menus into standing choice bars.

Choices share `data-test="select-option"` and `data-choice`; page pickers expose
the current choice in both layouts. Scope e2e selectors to the picker or popover:
a global select-option count no longer indicates whether a menu is open.

## Menus

Use `MenuRow::glyph` / `MenuItem` in `<menu-group class="segmented">` for compact
glyph bars. Preserve accessible labels and state-dependent tooltips; use danger
styling for destructive actions and disabled styling without removing slots.
Labeled list actions use normal menu rows. Do not add a second labeled button
style inside menus. Existing address-bound console controls need separate
consideration before conversion.

`ContextMenu` writes `popover` on its `<menu>`, and the floating look belongs
to that class; a bare `<menu>` is only a vertical list, which is how
`PageMenu` stands in a page. Anything else that floats over the page (address
suggestions, search matches) takes the `popover-surface` mixin. Style what a
menu holds by its own class, not by a `menu …` chain: a compact rotary is
`Rotary`'s `compact`, a press beside a menu identity is `identity-press`.

A thing named away from where it lives opens its own menu of places to go,
never of changes: a controller's name opens `ControllerMenu`, a strip's name
(`StripName`) opens `StripMenu`. A strip's own menu draws the same places
(`Places`) beside its edit presses. A name that opens one stays text, or a
token where it was one, and answers the pointer: a token lifts its ground, a
name in running text is underlined.

A row that switches a state on and off is `MenuRow::toggle`, which draws a
check box at its end. Rows that are alternatives to each other are
`MenuRow::choice`, which draws a radio mark. Style both by `.active`, not by
`aria-pressed`.

## Styling and measurements

Give an element whose look changes a class of its own and style that class;
do not reach it through a descendant or child chain from a parent. A compound
on the same element (`.btn.error-card-action`) is fine. An `<icon>` (and a
`.tap`) paints `--icon-color`, and without one it follows its text colour, so
an icon in a hint-coloured press is hint-coloured. To colour the icons inside
something, set `--icon-color` on that element: it reaches every icon within.
Colour a single icon with its own class (`danger`, `warning`, `primary`,
`success`), which wins over any ancestor's. Anything else an owner lends what
it holds travels the same way, as a custom property the element's own rule
reads: a strip sets `--unavailable-opacity` and `--unavailable-pointer` for
the `.unavailable` things inside it, rather than a `strip .unavailable` rule.

`index.scss` loads every module into a cascade layer, and a later layer beats
an earlier one whatever the specificity or file order. Put a rule in the layer
that says what it is:

- **reset:** the browser reset.
- **elements:** the document, element defaults (`row`, `column`, `icon`,
  taps, flags) and the layout modifiers (`gap-*`, `center`, `wrap`).
- **base:** shared looks every component starts from: `.btn`, `.input-text`,
  `.chip`, `soft-field`, `.segmented`, the form grid.
- **components:** one file per component, with the window chrome last. A
  component's own class beats the base look it sits on.
- **compositions:** what must win over any component look: the joined row's
  and joined control's corners, and the press a `.btn`, `.chip`, `<toggle>`,
  `<inline-toggle>` or `<block>` shows while it is held down.
- **utilities:** single-purpose overrides: `.offscreen`, the icon colour
  classes, reduced motion.

Inside a layer, specificity still decides. Keep context selectors in
`:where()` so they stay flat, and never add `!important`: in an early layer it
beats every later one.

Rust supplies data the stylesheet cannot know through CSS custom properties;
CSS owns presentation rules. Give properties fallbacks for the unmeasured state.
Keep paired Rust/Sass measurement constants synchronized; reuse or generate a
shared value instead of adding another unexplained duplicate.

Reuse `grip($vertical)` in `_mixins.scss` for draggable dividers. Callers own
placement, thickness, z-index and held-state selector. Reuse the pre/post-fader
tint mixins and localized explanations for plugin slots and matrix effect bands.
A tint must not be the only explanation of signal position.

## Visual language

Surfaces and tints carry state; outlines do not. The shared pieces live in
`_mixins.scss`; reach for them before writing a one-off.

- **Fields and pickers:** `soft-field`. A filled `$raised-color` surface,
  `$soft-control-height` tall, `$border-radius-lg`, no ring. Hover lifts to
  `$raised-high-color`; focus rings in the primary colour. A disabled field
  dims instead of turning into an outline.
- **Chosen or on:** `soft-lit`, a primary tint with lifted primary text.
  Solid `lit` is kept for mute and solo.
- **Every press answers the pointer:** it changes under the pointer, shows a
  held press, and looks different while on. A component that restyles a base
  press's ground or opacity takes those states over, so it states its own
  `:hover` and, where it can be on, `.active`: a raised ground lifts to
  `$raised-high-color`, a transparent one takes `$raised-color`, a colour wash
  deepens to `$port-tint-keen`. Where the pointer's answer belongs to the row
  around a press, the row states it. The held press is drawn in the
  compositions layer and needs nothing from a component.
- **Armed record:** `record-lit`, the same red tint wherever a record press is
  armed: strips, lane heads, strip settings, menus and the transport. The
  transport's record press also pulses slowly while armed.
- **Armed removal:** `danger-lit`, a soft danger tint, while a remove press
  waits for its confirmation; never a solid fill.
- **Strip edit presses:** the eye and the bin an unlocked strip shows are a
  `press-row($fill: true)`, drawn like the mute and solo row. The eye's glyph
  already says whether the strip is shown, so it keeps its plain ground while
  on.
- **Short sets of choices:** `choice-track(child)`, a recessed
  `$sunken-color` track holding transparent options, with `soft-lit` on the
  chosen one. Used for Capture, the audio backend, the port and routing filters.
- **Mute, solo and arm rows:** `press-row($fill)`, separate `$menu-row-height` blocks with a
  small gap and small letters. Strips pass `$fill: true` to share their width.
- **Section headings and menu labels:** `section-label` (small caps in the hint
  colour). A hairline above a heading separates sections; no underline.
- **Joined controls** (a field and its button, a picker and its tap): the
  `.joined` class, built on the `joined` mixin: a 2px gap, every child
  `$soft-control-height` tall and soft, only the outer corners rounded, and an
  icon-only press square at whatever height it stands. `TextInput`,
  `RoutePicker` and `NameColour` wear it. The field comes first and its
  presses follow it. Children never set their own corners; configuration rows,
  strip layout rows and raw setting presses take the same mixin without the
  fixed height.
- **Typed numbers** are a stepper: `NumberField` draws a minus press before
  the field and a plus press after it (`.number-stepper`, the `joined` mixin
  without the fixed height), icon-only press squares beside a centred number,
  and the browser's own spinner is hidden. A press steps by the field's step
  and is disabled where that step would leave the range, never clamping onto
  the bound; the arrow keys step the same way. Two steppers sharing a line
  stand in a `number-pair`, which wraps them onto two lines where the column
  is too narrow. Every number input is a `NumberField`.
- **Forms** own their grid and where their direct children stand, nothing
  else: no `.form …` rule styles what a field is. A field wears its look
  itself: `TextInput`, `NumberField` and `Select` write `.soft-field`, with
  `soft=false` where one stands in a menu or a bar, and a hand-written input in
  a form writes `soft-field` too. A choice table is `choice-table`, a format
  readout in a form is `Format`'s `track`, a warning banner in a form is
  `banner-note`.
- **Read-only values** in a narrow form are one key/value row, value
  right-aligned, with a faint divider.
- **On/off settings** in a narrow form keep the switch on the label's line.
- **Text sizes:** forms `$font-size-form`, menus and list rows
  `$font-size-menu`, details and hints `$font-size-detail`, small labels and
  key chips `$font-size-caption`, counts and picker entries `$font-size-tiny`,
  a group title `$font-size-title`, the name of what a window shows
  `$font-size-subject`, a single leading figure `$font-size-headline`. A size
  is fixed, never a fraction of its parent's; the `em` tokens (`$text-sm`,
  `$text-lg`, `$text-xl`) are for help prose and headings.
- **Control heights** come from the scale in `_variables.scss`, never a
  literal: `$compact-press-height` (22px) for grips and lane presses,
  `$bar-control` (24px) for toolbar and path presses, `$row-press-height`
  (26px) for presses inside a row, `$menu-row-height` (28px) for menu rows,
  press rows and error actions, `$soft-control-height` (30px) for soft fields
  and joined controls, `$input-height` (32px) for the plain `.btn`, `Toggle`,
  `Block` and `.input-text`, `$heading-row-height` (34px) for window titles
  and folder toggles, and `$browse-row-height` (36px) for browsing rows. The
  plain controls stay at 32px; inside a form or a joined control they take
  the 30px soft height.
- **Quiet by default** where things are browsed: a browsing list's row
  actions are icon-only and transparent until hovered, a folder's own buttons
  appear on hover, and destructive text actions turn red only on hover. A
  configuration list shows its presses instead (see Lists). A control-sized
  quiet press is `.quiet` on a `.btn` or `Toggle`, tinted with `soft-lit`
  while pressed; `.quiet.row-press` is the square press inside a browsing
  row.
- **Strip colour:** `port-colour` washes the surface with `$port-tint` of the
  strip's colour and lifts its text; `port-wash($amount, $ground)` gives the
  same wash at another strength or over another surface. Wash the whole thing
  the colour belongs to (a strip, a lane head, a list row), never just its
  text, and deepen it with `$port-tint-keen` for selected or aimed rather than
  covering it. Things with no colour of their own keep their plain surface. A
  meter drawn inside such a band uses `meter-track`, inset `$meter-inset` with
  a track in the band's own colour.
- **Empty messages:** `.empty-page` for a window or panel with nothing to show,
  centred at the top; `.empty-note` for an empty list or section, in place.
  Both are hint-coloured at `$font-size-menu`.
- **Selection:** a soft primary tint. Consecutive selected rows merge into one
  block, and a row's check mark toggles just that row.
- **Alignment:** within a window, fills share the gutter as their left and
  right edge, and the icons and text in the title, toolbar, navigation, rows
  and forms line up on the icon column (see Layout).
- **Explanations:** a condition shows as one short line, with a warning icon
  where something is wrong; the full explanation goes in help (`Help`, the `?`
  mark), never as a paragraph in the body. A setting locked by a startup option
  says so in its own help.
- **Manual figures:** a diagram in the help is drawn from the app's own
  pieces (`components/figure.rs`, named in a `livemix` fence like a demo),
  never shipped as a picture: strip name chips in their desk colours,
  `section-label` headings, wires in the hint colour, and the pre/post-fader
  tints, so it follows the theme and reads at the docked width. It stands in
  the same frameless `$sunken-color` well as a demo.
- **Errors:** a card in the place of the content it replaces, with the message
  and its action (Try again) on one line: `.error-card`, with
  `error-card-icon`, `error-card-text` and an `error-card-action` button.
- **App notices:** something about the whole page rather than any window
  (the page is out of date with the desk, saving to the desk is failing) is a
  `Banner` with the `app-notice` class inside the `app-notices` column: a
  floating card at the bottom centre over the workspace, a warning icon and
  one short line, with its Help detail if it has one. An action, when there
  is one, is the Banner's child, an `app-notice-action` press in the primary
  tint, wrapped under the line when narrow; a notice that clears itself has
  none. Several notices stack in the column, each wrapping on its own.
- **Paths:** do not print long paths; offer Copy and Open (or Show in folder).
- **Words match the side:** the recording side says record, the playback side
  says play.
- **Contrast:** hint-coloured text and raised buttons need a dark surface;
  never fill a row or card with `$raised-color` behind them. Secondary text on
  a raised row (a joined cell) is the text colour sunk a little, not the hint
  colour.
- **Spacing:** keep a window's vertical and horizontal padding in proportion,
  and row gaps in proportion to column gaps.
- **Adding:** "add a ..." buttons are dashed ghosts, through any restyle,
  and say what they add.
- **Window titles:** a window alone in its dock draws its title as a single
  active tab.
- **Keys and mouse presses** in shortcuts are chips: `kbd.key` for a key, with a
  slightly heavier bottom edge, and `.mouse-act` for a mouse press, with the
  pressed button lit on its glyph.
