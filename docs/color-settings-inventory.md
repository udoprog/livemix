# User-Configurable Color Inventory

Every place in the codebase where a user can choose a color, traced from the
UI controls down to the persisted setting.

The line numbers below were taken while the inventory was written and drift
with the next edit to each file; the file and the name beside it are what to
search for. The inventory describes the state *before* `ColorSelect` replaced
`ColorInput`, which is what makes it a record of what had to be unified.

Two color properties exist:

- `color` — the entity's color band/swatch (`ConfigField::Color`, key `"color"`)
- `text_color` — the color its name is written in (`ConfigField::TextColor`,
  key `"text-color"`)

Both live on `api::Style` (`crates/api/src/lib.rs:3892`), persisted as keyed
JSON config values via `Style::set_config` (`crates/api/src/lib.rs:3920`).
`Color::EMPTY` is the "no color chosen" sentinel; `Style::seeded(..)` derives a
deterministic pair for entities that have not been styled.

The single editing widget is `ColorInput` (`crates/web/src/components/color_input.rs`):
a native `<input type="color">` swatch + a dice "random colour" button (which
rolls a whole `Style` when the caller passes `onroll`) + a clear button
(`Color::EMPTY`). Display-only dot: `Swatch` (`crates/web/src/components/swatch.rs`).

Locale strings: `crates/web/locales/en-US.ftl`.

---

## 1. Ports / Buses / DCAs (strip config window)

- Entity types: Port, Bus, DCA (one shared settings window, selected by noun)
- Files: `crates/web/src/components/config.rs:520-554` (`colour_fields` block),
  handlers at `config.rs:230-252` (`Msg::SetColor` / `Msg::SetTextColor` /
  `Msg::SetStyle`); targets enumerated at `config.rs:1022-1080`
  (`config-noun-port`, `config-noun-bus`, `config-noun-dca`, plus controller
  and node nouns below)
- Labels: `config-colour` = "Colour", title "Colour for this {noun}", hint
  "Colour band for this {noun}. Clear to remove the band."
  `config-text-colour` = "Text colour", title "Text colour for this {noun}",
  hint "Name colour for this {noun}. Clear to use the default." (ftl 1181-1186)
- TWO ColorInputs per entity (color + text color, second one `rollable=false`).
  The dice rolls both together (`Msg::SetStyle`).
- Storage: Port → `port_config` row (`ConfigRowSet::PORT` / `PORT_ROW`,
  `crates/api/src/config_field.rs:195-224`); Bus → `bus_config` (`BUS`/`BUS_ROW`,
  222-256); DCA → `dca_config` (`DCA`/`DCA_ROW`, 268-282). Applied client-side in
  `Port`/`Bus`/`Dca::set_config` (`crates/web/src/state.rs:621-640, 297-310, 338-350`).
- Inline in a list? No — this is the settings window, not a list row.

## 2. Controllers

Two surfaces:

a) Controllers list (INLINE — flagged):
- File: `crates/web/src/components/controllers.rs:708-711`
- A `ColorInput` sits directly in each row of the controllers list
  (`EntityTable` row, next to the drag handle and name), title
  `controllers-color` = "Controller colour" (ftl 1583).
- Storage: the whole `api::Controller` struct (which carries `color` and
  `text_color`, `crates/api/src/controller.rs:90-98`) is one JSON value under
  `controller[<id>]` (`Controller::key`, scope Global). Not keyed fields — the
  row is rewritten whole via `controllers::set_color` (controllers.rs:240) /
  `set_text_color` (:252).
- Only ONE color input here (no text-color control in the row, though
  `text_color` is stored). Not rollable (no `onroll` passed).

b) Config window (shared with ports):
- Same `config.rs` colour_fields block as §1, noun `config-noun-controller`
  (`config.rs:1060`); writes go through `controllers::set_color`/`set_text_color`
  (`config.rs:233-246`). TWO ColorInputs (color + text colour), dice rolls both.

## 3. Graph nodes (devices)

- Entity type: Node (a device out in the graph)
- Files: seeded style `crates/web/src/components/nodes.rs:26-56`
  (`Node::seeded_style`); setters `nodes.rs:107` / `:118`.
- UI: config window only — noun `config-noun-node` (`config.rs:1072`),
  same colour_fields block as §1; handlers dispatch to `nodes::set_color` /
  `set_text_color` (`config.rs:231-244`). TWO ColorInputs, dice rolls both.
- Storage: whole `api::Node` JSON under `node[<id>]` (fields `color`,
  `text_color`, `crates/api/src/node.rs:28-35`).
- Inline in a list? No.

## 4. Sessions

- File: `crates/web/src/components/session_config.rs:199-225`
- Labels: `session-colour-hint` = "Identify this session by colour. Clear to
  remove the swatch.", title "Session colour"; `session-text-colour-hint` =
  "Colour of the session name. Clear to use the default.", title "Session text
  colour" (ftl 86-89).
- TWO ColorInputs (color, rollable with `onroll` = whole-style roll; text
  colour, not rollable). Messages `SetColor`/`SetTextColor`/`SetStyle`
  (`session_config.rs:117-127`).
- Storage: per-field keys under the session row — `ConfigRowSet::SESSION`
  (name, color, text-color; `config_field.rs:304-310`), sent as
  `set_session_config(field.key(), Value)` (`session_config.rs:304-311`).

## 5. Mixers (mix views) — INLINE in toolbar AND settings window

a) Toolbar identity menu (INLINE — flagged):
- File: `crates/web/src/components/toolbar.rs:640-656` (`menu-identity`)
- One `ColorInput` directly in the toolbar menu row for the active mixer,
  title `mix-color` = "Mixer colour" (ftl 259). NOT rollable; seeded default
  passed as `auto` (`mix_view.color_of`), stored choice via
  `mix_view.chosen_color` (`crates/web/src/components/mix_view.rs:731-745`).
- One color only (no text colour in the toolbar).

b) Mixer settings window:
- File: `crates/web/src/components/mix_settings.rs:118-130`
- Label key `config-colour`, title `mix-color` = "Mixer colour". ONE ColorInput
  (color only; mixers have no text_color field). Message `SetColor` →
  `MixView::set_color` (`mix_settings.rs:84`).
- Storage: whole mixer config row (name + color + layout…) under `mix[<id>]`
  (`mix_key`, `config_field.rs:487`); comment at mix_settings.rs:258 in ftl:
  deliberately "same argument, same wording, as `surface-color`", and there is
  no text colour "same argument".

## 6. Surfaces (control surfaces) — INLINE in toolbar AND settings window

a) Toolbar identity menu (INLINE — flagged):
- File: `crates/web/src/components/toolbar.rs:806-837` (same `menu-identity`
  block, surface branch at :836-837), title `surface-color` = "Surface colour"
  (ftl 314). One ColorInput, not rollable; `SurfaceView::set_color`
  (`crates/web/src/components/surface_view.rs:542`).

b) Surface settings window:
- File: `crates/web/src/components/surface_settings.rs:108-120`
- Label `config-colour`, title `surface-color`. ONE ColorInput, no text
  colour. Storage identical to mixers: row under `surface[<id>]`
  (`surface_key`, `config_field.rs:506`).

## 7. Recording tracks (lanes)

- Entity type: Track (recording lane in the tracks editor)
- Model: `Track.style` (`Style`, color + text_color) applied in
  `Track::set_config` (`crates/web/src/state.rs:335-350`); row set
  `ConfigRowSet::TRACK_ROW` includes Color + TextColor
  (`config_field.rs:375-391`); request `SetTrackConfigRequest`
  (`crates/api/src/protocol.rs:672-678`, "Rename a track, or recolour it");
  server side `shared::set_track_config`
  (`crates/livemix/src/shared/shared/state/tracks.rs:869`).
- UI, when the inventory was written: **no color picker anywhere in the tracks
  UI** — `tracks.rs` only set Name and Height via `set_track_config`
  (`Tracks::update`); it only *displayed* the target strip's swatch
  (`strip_swatch`).
- UI now: a `ColorSelect` in the lane's own menu, beside the name it renames
  the track with (`Tracks::lane_menu`, `tracks/lane.rs`), writing Color and
  TextColor through the same `set_track_config` (`Msg::Recolor`).
- The lane is drawn in the **track's own** colors, not the strip's
  (`track.style.port_style()` on the lane, worn by `.tracks-title` through the
  `port-colour` mixin) — an earlier reading of this file said the strip's, and
  that was wrong. A lane with no colour of its own falls back to the plain
  field background; the strip's own colour is only ever shown as the swatch
  beside the source and playback rows in the menu.
- Inline in a list? No. The colour is chosen in the lane menu, where the rename
  is; the lane head itself carries only what fits beside the takes.

## 8. Non-entity color settings (not per-entity, listed for completeness)

- Analyzer plot scheme (`analyzer-scheme` = "Colours",
  `analyzer_settings.rs:75`): a scheme choice, not a color picker.
- Session colour theme (`theme-hint`, ftl 1116): theme enum, not a picker.
- Everything else grep surfaced (`meter.rs`, `rotary.rs`, `dsp.rs`,
  `rta.rs`, `piano_roll.rs`, `theme.rs`, `colours.rs`) is drawn/fixed UI
  coloring, not user-configurable.

---

## Summary of UI patterns

| Entity | Where edited | # color inputs | Inline in list? | Storage |
|---|---|---|---|---|
| Port | config window | 2 (colour + text) | No | `port_config` keyed fields |
| Bus | config window | 2 | No | `bus_config` keyed fields |
| DCA | config window | 2 | No | `dca_config` keyed fields |
| Controller | list row + config window | 1 in row (colour only) / 2 in window | **YES — controllers list row** | whole-JSON `controller[<id>]` |
| Node | config window | 2 | No | whole-JSON `node[<id>]` |
| Session | session window | 2 (colour rollable) | No | session keyed fields |
| Mixer | toolbar menu + mixer window | 1 each | **YES — toolbar identity menu** | whole row `mix[<id>]` |
| Surface | toolbar menu + surface window | 1 each | **YES — toolbar identity menu** | whole row `surface[<id>]` |
| Track | lane menu | 2 (colour + text) | No | track keyed fields |

Inline color selection spots to flag for the unified component design:
1. Controllers list row (`controllers.rs:708`) — colour only, no text colour,
   no roll, stored via whole-row rewrite.
2. Toolbar identity menu for mixers (`toolbar.rs:652`) and surfaces
   (`toolbar.rs:806`-surface branch) — one colour, seeded `auto` fallback.

Inconsistencies worth noting for the unified component:
- Mixers/surfaces have one color property; ports/buses/DCAs/controllers/
  nodes/sessions have two (color + text color).
- The dice ("random colour") rolls both properties only where `onroll` is
  wired (config window, session); the controllers row and toolbar pickers
  cannot roll.
- Controllers store their colors inside a whole-struct JSON row, while
  ports/buses/DCAs/sessions store per-field keys; a unified component must
  accommodate both write paths (see `raw.rs:529/621/686/987`, which special-
  cases Color/TextColor fields).
- Tracks carried color + text colour in the model and wire protocol with no
  editor at all; the lane menu's `ColorSelect` is that editor, so the wire
  contract is now something an interface can set.
