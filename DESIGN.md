# Design

Current UI patterns for the Yew frontend. Project policy and architecture live
in the livemix kanban description; usage belongs in the in-app Help. Prefer an
existing component before adding another implementation of the same behavior.

## Layout

Use `<row>` and `<column>` for ordinary horizontal and vertical stacks, or the
builders in `crates/web/src/components/layout.rs`. `<col>` is a void HTML element,
not a container. Both stacks use the house gap and `min-width: 0`.

- `gap-sm`, `gap-lg`, `gap-none`: structural spacing variations.
- `center`: cross-axis alignment; `row.wrap`: wrapping.
- `fill`: grow along the parent's main axis.
- `.segmented` / `.segmented-column`: fused controls, not spaced stacks.

Keep exceptional gaps on a scoped class. Structural `$padding-*` spacing and
font-relative `$text-gap-*` icon/text spacing serve different purposes; avoid
expanding the shared vocabulary for a single use.

Keep routing grids, strip shells, plugin rails, waveforms, piano rolls and
analyzers specialized where their geometry requires it. Build their ordinary
controls from shared components. Matrix and patchbay styling should agree.

## Controls and shared structures

| Need | Existing component |
| --- | --- |
| Pressed state in a form | `Toggle`; `Switch` for a labeled form switch |
| Compact icon press outside a form | `InlineToggle` |
| Pressable value display | `PressReadout` |
| Menu action or confirmation | `MenuItem`, `ContextMenu`, `Confirm` |
| Field, number, color or explanation | `form`, `TextInput`, `NumberField`, `ColorSelect`, `Note` |
| Repeated table, filter or notice | `EntityTable`, `FilterBar`, `Banner` |
| Console control | `Channel`, `Meter`, `Rotary`, `Slider` |

Use the existing pressable behavior for keyboard activation and ARIA state.
Menu openers expose expanded/has-popup state, not a false pressed state.
`LinkToggle` is a routing cell with multiple connection states; it is not a
boolean form toggle. Keep raw `<icon name="...">` and `<flag code="...">`
elements rather than adding wrappers with no behavior.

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
glyph bars. Preserve accessible labels and state-dependent tooltips; use active
state for toggles, danger styling for destructive actions, and disabled styling
without removing slots. Labeled list actions use normal menu rows. Do not add a
second labeled button style inside menus. Existing address-bound console
controls need separate consideration before conversion.

## Styling and measurements

Rust supplies data the stylesheet cannot know through CSS custom properties;
CSS owns presentation rules. Give properties fallbacks for the unmeasured state.
Keep paired Rust/Sass measurement constants synchronized; reuse or generate a
shared value instead of adding another unexplained duplicate.

Reuse `grip($vertical)` in `_mixins.scss` for draggable dividers. Callers own
placement, thickness, z-index and held-state selector. Reuse the pre/post-fader
tint mixins and localized explanations for plugin slots and matrix effect bands.
A tint must not be the only explanation of signal position.
