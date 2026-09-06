//! What one control surface holds, and how the set of them is stored.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::ValueExt;
use musli::{Decode, Encode};
use yew::prelude::*;

use crate::components::{ControlAddress, ControlAddressExt, Widget};
use crate::l10n::L10n;
use crate::stored::is_default;

/// A stored surface read at a version this build does not know reads as no
/// surface at all rather than as a half-read one; see [`SurfaceConfigs::decode`].
const SURFACE_VERSION: u32 = 2;

/// How many columns a surface has until somebody says otherwise.
pub(crate) const DEFAULT_COLUMNS: usize = 8;

/// How many rows a surface reads in until somebody says otherwise. Four, so an
/// empty surface is a grid to drop into rather than a line, and so a fader has
/// somewhere to be two or three squares tall against the knobs beside it.
pub(crate) const DEFAULT_ROWS: usize = 4;

/// The widest and tallest a single cell may be, which is also as wide as a
/// surface may be. A bound rather than a taste: the geometry is stored, and a
/// row that arrives claiming ten thousand columns is a browser that stops
/// answering while it lays them out.
pub(crate) const MAX_SPAN: usize = 32;

pub(crate) type SurfaceId = api::SurfaceId;

/// One cell: which control, where, and how big.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) address: ControlAddress,
    pub(crate) col: usize,
    pub(crate) row: usize,
    pub(crate) w: usize,
    pub(crate) h: usize,
    pub(crate) widget: Option<Widget>,
}

impl Cell {
    /// A new cell for one control, at the size that control's own widget is
    /// worth ([`Widget::span`]) rather than at one square.
    pub(crate) fn new(address: ControlAddress, col: usize, row: usize) -> Self {
        let (w, h) = address.default_widget().span();

        Self {
            address,
            col,
            row,
            w,
            h,
            widget: None,
        }
    }

    /// What this cell is drawn as, resolved once here so no surface has to ask
    /// the question twice and get two answers.
    pub(crate) fn widget(&self) -> Widget {
        self.widget.unwrap_or_else(|| self.address.default_widget())
    }

    /// Whether this cell covers a square of the grid.
    pub(crate) fn covers(&self, col: usize, row: usize) -> bool {
        col >= self.col && col < self.col + self.w && row >= self.row && row < self.row + self.h
    }

    /// Whether two cells would sit on top of one another. A grid with two
    /// controls in one square has no rendering, so a drop that would make one is
    /// refused rather than drawn.
    fn overlaps(&self, other: &Cell) -> bool {
        self.col < other.col + other.w
            && other.col < self.col + self.w
            && self.row < other.row + other.h
            && other.row < self.row + self.h
    }
}

/// One control surface: what it is called, how wide it is, and what is on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SurfaceConfig {
    pub(crate) name: String,
    pub(crate) color: api::Color,
    pub(crate) columns: usize,
    pub(crate) rows: usize,
    pub(crate) cells: Vec<Cell>,
}

impl Default for SurfaceConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            color: api::Color::EMPTY,
            columns: DEFAULT_COLUMNS,
            rows: DEFAULT_ROWS,
            cells: Vec::new(),
        }
    }
}

impl SurfaceConfig {
    /// How many rows this surface draws: the number it was given, and never
    /// fewer than it takes to draw everything on it.
    pub(crate) fn rows(&self) -> usize {
        self.cells
            .iter()
            .map(|cell| cell.row + cell.h)
            .max()
            .unwrap_or(0)
            .max(self.rows)
    }

    /// Whether a rectangle is clear, ignoring one cell — the one being moved,
    /// which must not be found to collide with where it already is.
    pub(crate) fn free(&self, at: &Cell, ignoring: Option<usize>) -> bool {
        if at.col + at.w > self.columns || at.row + at.h > self.rows() || at.w == 0 || at.h == 0 {
            return false;
        }

        !self
            .cells
            .iter()
            .enumerate()
            .any(|(index, cell)| Some(index) != ignoring && cell.overlaps(at))
    }

    /// The first place this cell fits, reading across and then down — which is
    /// where a control added from the menu lands, since the menu says *what* and
    /// the surface is left to say where.
    pub(crate) fn place(&self, cell: &Cell) -> (usize, usize) {
        for row in 0..self.rows() {
            for col in 0..self.columns {
                if self.free(&Cell { col, row, ..*cell }, None) {
                    return (col, row);
                }
            }
        }

        (0, self.rows())
    }

    /// Where a cell naming this control already sits, if one does. What tells
    /// the menu whether it is offering to add or to remove.
    pub(crate) fn find(&self, address: ControlAddress) -> Option<usize> {
        self.cells.iter().position(|cell| cell.address == address)
    }

    /// The same surface with one more control on it, in the first place that
    /// control fits.
    pub(crate) fn with_control(&self, address: ControlAddress) -> Self {
        if self.find(address).is_some() {
            return self.clone();
        }

        let mut cell = Cell::new(address, 0, 0);

        cell.h = cell.h.min(self.rows());

        let (col, row) = self.place(&cell);
        cell.col = col;
        cell.row = row;

        let mut next = self.clone();

        if row + cell.h > self.rows() {
            next.rows = row + cell.h;
        }

        next.cells.push(cell);
        next
    }

    pub(crate) fn without_cell(&self, index: usize) -> Self {
        let mut next = self.clone();

        if index < next.cells.len() {
            next.cells.remove(index);
        }

        next
    }

    /// The same surface with one cell moved, or unchanged if it would not fit.
    pub(crate) fn moved(&self, index: usize, col: usize, row: usize) -> Self {
        let Some(cell) = self.cells.get(index) else {
            return self.clone();
        };

        let moved = Cell { col, row, ..*cell };

        if !self.free(&moved, Some(index)) {
            return self.clone();
        }

        let mut next = self.clone();
        next.cells[index] = moved;
        next
    }

    /// The same surface with one cell resized, or unchanged if it would not fit.
    pub(crate) fn resized(&self, index: usize, w: usize, h: usize) -> Self {
        let Some(cell) = self.cells.get(index) else {
            return self.clone();
        };

        let sized = Cell {
            w: w.clamp(1, MAX_SPAN),
            h: h.clamp(1, MAX_SPAN),
            ..*cell
        };

        if !self.free(&sized, Some(index)) {
            return self.clone();
        }

        let mut next = self.clone();
        next.cells[index] = sized;
        next
    }

    /// The same surface with one cell drawn differently, or told to go back to
    /// its control's own default.
    ///
    /// The cell then takes that widget's [`Widget::span`], which is the only
    /// place a span is asked for after a control has landed: a fader is ridden
    /// down two squares and a slider across two, so a face swapped in place
    /// would otherwise be drawn into the box the one before it asked for. Where
    /// there is no room the cell keeps the size it has rather than the choice
    /// being refused — what was asked for was the face, not the grid.
    pub(crate) fn with_widget(&self, index: usize, widget: Option<Widget>) -> Self {
        let mut next = self.clone();

        let Some(cell) = next.cells.get_mut(index) else {
            return next;
        };

        cell.widget = widget;

        let (w, h) = cell.widget().span();
        next.resized(index, w, h)
    }

    pub(crate) fn with_name(&self, name: String) -> Self {
        Self {
            name,
            ..self.clone()
        }
    }

    /// The same surface in another colour, or back to the one its identifier
    /// gives it ([`api::Color::EMPTY`]).
    pub(crate) fn with_color(&self, color: api::Color) -> Self {
        Self {
            color,
            ..self.clone()
        }
    }

    /// The same surface a different number of rows tall.
    pub(crate) fn with_rows(&self, rows: usize) -> Self {
        Self {
            rows: rows.clamp(1, MAX_SPAN),
            ..self.clone()
        }
    }

    /// The same surface a different number of columns wide. Cells hanging off
    /// the new right-hand edge are pulled back inside it rather than dropped: a
    /// narrower surface is a surface being tidied, not one being emptied.
    pub(crate) fn with_columns(&self, columns: usize) -> Self {
        let columns = columns.clamp(1, MAX_SPAN);
        let mut next = self.clone();
        next.columns = columns;

        for cell in &mut next.cells {
            cell.w = cell.w.min(columns);
            cell.col = cell.col.min(columns - cell.w);
        }

        next
    }

    fn to_stored(&self) -> StoredSurface {
        StoredSurface {
            version: SURFACE_VERSION,
            name: self.name.clone(),
            color: self.color,
            columns: self.columns,
            rows: self.rows,
            cells: self
                .cells
                .iter()
                .map(|cell| StoredCell {
                    address: cell.address.to_string(),
                    col: cell.col,
                    row: cell.row,
                    w: cell.w,
                    h: cell.h,
                    widget: cell.widget.map(|w| w.name().to_owned()),
                })
                .collect(),
        }
    }

    fn from_stored(stored: StoredSurface) -> Self {
        Self {
            name: stored.name,
            color: stored.color,
            columns: stored.columns.clamp(1, MAX_SPAN),
            rows: stored.rows.clamp(1, MAX_SPAN),
            cells: stored
                .cells
                .into_iter()
                .filter_map(|cell| {
                    Some(Cell {
                        address: cell.address.parse().ok()?,
                        col: cell.col.min(MAX_SPAN),
                        row: cell.row,
                        w: cell.w.clamp(1, MAX_SPAN),
                        h: cell.h.clamp(1, MAX_SPAN),
                        widget: cell.widget.as_deref().and_then(Widget::from_name),
                    })
                })
                .collect(),
        }
    }
}

fn default_columns() -> usize {
    DEFAULT_COLUMNS
}

fn is_default_columns(columns: &usize) -> bool {
    *columns == DEFAULT_COLUMNS
}

fn default_rows() -> usize {
    DEFAULT_ROWS
}

fn is_default_rows(rows: &usize) -> bool {
    *rows == DEFAULT_ROWS
}

fn one() -> usize {
    1
}

fn is_one(value: &usize) -> bool {
    *value == 1
}

/// One surface, as it is stored.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredSurface {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    name: String,
    #[musli(default, skip_encoding_if = is_default)]
    color: api::Color,
    #[musli(default = default_columns, skip_encoding_if = is_default_columns)]
    columns: usize,
    #[musli(default = default_rows, skip_encoding_if = is_default_rows)]
    rows: usize,
    #[musli(default, skip_encoding_if = is_default)]
    cells: Vec<StoredCell>,
}

#[derive(Debug, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredCell {
    address: String,
    #[musli(default, skip_encoding_if = is_default)]
    col: usize,
    #[musli(default, skip_encoding_if = is_default)]
    row: usize,
    #[musli(default = one, skip_encoding_if = is_one)]
    w: usize,
    #[musli(default = one, skip_encoding_if = is_one)]
    h: usize,
    #[musli(default, skip_encoding_if = is_default)]
    widget: Option<String>,
}

/// Every control surface the session has.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct SurfaceConfigs {
    surfaces: BTreeMap<SurfaceId, SurfaceConfig>,
}

impl SurfaceConfigs {
    /// Per session, for the reason a mixer's arrangement is: what somebody has
    /// put in front of themselves is the whole of what a session is for.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Session;

    /// One surface's settings, or the defaults for one not stored — which is
    /// what a window opened before anything was put on it reads.
    pub(crate) fn get(&self, id: SurfaceId) -> SurfaceConfig {
        self.surfaces.get(&id).cloned().unwrap_or_default()
    }

    /// Every surface there is, in a stable order, so a row of tabs does not
    /// reshuffle itself when one of them is edited.
    pub(crate) fn ids(&self) -> Vec<SurfaceId> {
        self.surfaces.keys().copied().collect()
    }

    /// The id a new surface takes: drawn at random, never counted, for the
    /// reason [`crate::components::MixConfigs::new_id`] gives at length — a
    /// number one past the highest is two browsers each taking the other's
    /// arrangement for its own, and a reused one inherits a closed surface's
    /// cells.
    pub(crate) fn new_id(&self) -> SurfaceId {
        loop {
            let id = SurfaceId::new(crate::ui::random_u64());

            if !id.is_empty() && !self.surfaces.contains_key(&id) {
                return id;
            }
        }
    }

    pub(crate) fn with(&self, id: SurfaceId, config: SurfaceConfig) -> Self {
        let mut next = self.clone();
        next.surfaces.insert(id, config);
        next
    }

    pub(crate) fn without(&self, id: SurfaceId) -> Self {
        let mut next = self.clone();
        next.surfaces.remove(&id);
        next
    }

    /// Read one surface back, or `None` for a payload at a version this build
    /// does not know.
    pub(crate) fn decode(value: &api::Value) -> Option<SurfaceConfig> {
        let stored: StoredSurface = value.decode()?;

        if stored.version != SURFACE_VERSION {
            return None;
        }

        Some(SurfaceConfig::from_stored(stored))
    }

    pub(crate) fn encode(&self, id: SurfaceId) -> Option<api::Value> {
        api::value_of(&self.surfaces.get(&id)?.to_stored())
    }

    /// The same set built from whatever rows arrived, and nothing else: no
    /// surface is invented to stand in for a missing one, and no rows at all is
    /// a session with no surfaces — which is the ordinary case, since a surface
    /// is something somebody makes rather than something livemix ships.
    pub(crate) fn from_rows(rows: impl IntoIterator<Item = (SurfaceId, SurfaceConfig)>) -> Self {
        Self {
            surfaces: rows.into_iter().collect(),
        }
    }
}

/// The surfaces as everyone else sees them: every surface's stored arrangement,
/// which of them are unlocked, and the ways of changing either.
#[derive(Clone, PartialEq)]
pub(crate) struct SurfaceView {
    configs: Rc<SurfaceConfigs>,
    editing: Rc<BTreeSet<SurfaceId>>,
    set_configs: Callback<SurfaceConfigs>,
    set_editing: Callback<(SurfaceId, bool)>,
}

impl SurfaceView {
    pub(crate) fn new(
        configs: Rc<SurfaceConfigs>,
        editing: Rc<BTreeSet<SurfaceId>>,
        set_configs: Callback<SurfaceConfigs>,
        set_editing: Callback<(SurfaceId, bool)>,
    ) -> Self {
        Self {
            configs,
            editing,
            set_configs,
            set_editing,
        }
    }

    /// Nothing stored, nothing wired - what a component with no provider above
    /// it gets instead of panicking. See `crate::ctx`.
    pub(crate) fn detached() -> Self {
        Self::new(
            Rc::new(SurfaceConfigs::default()),
            Rc::new(BTreeSet::new()),
            Callback::noop(),
            Callback::noop(),
        )
    }

    pub(crate) fn config(&self, id: SurfaceId) -> SurfaceConfig {
        self.configs.get(id)
    }

    pub(crate) fn ids(&self) -> Vec<SurfaceId> {
        self.configs.ids()
    }

    pub(crate) fn name_of(&self, id: SurfaceId, l10n: &L10n) -> AttrValue {
        let config = self.configs.get(id);

        if !config.name.is_empty() {
            return AttrValue::from(config.name);
        }

        l10n.text("surface-untitled")
    }

    /// **What tells two untitled surfaces apart**, which is the whole reason a
    /// surface has a colour: [`Self::name_of`] answers *Surface* for every one of
    /// them, so a menu offering three of them offered the same row three times.
    pub(crate) fn color_of(&self, id: SurfaceId) -> api::Color {
        let stored = self.configs.get(id).color;

        if stored != api::Color::EMPTY {
            return stored;
        }

        api::Style::seeded(id.get()).color
    }

    /// The colour as it is *stored*, which is what a picker is opened on: the
    /// difference between "this colour" and "the one it would have anyway" is
    /// exactly what the picker's clear button is for, and a resolved colour
    /// handed to it would leave nothing to clear.
    pub(crate) fn chosen_color(&self, id: SurfaceId) -> api::Color {
        self.configs.get(id).color
    }

    pub(crate) fn set_color(&self, id: SurfaceId, color: api::Color) {
        self.set_config(id, self.configs.get(id).with_color(color));
    }

    /// Whether one surface may be rearranged: cells moved, resized and removed.
    pub(crate) fn editing(&self, id: SurfaceId) -> bool {
        self.editing.contains(&id)
    }

    pub(crate) fn set_editing(&self, id: SurfaceId, editing: bool) {
        if self.editing(id) != editing {
            self.set_editing.emit((id, editing));
        }
    }

    /// Store one surface, unless it already says exactly this.
    pub(crate) fn set_config(&self, id: SurfaceId, config: SurfaceConfig) {
        if self.configs.get(id) == config {
            return;
        }

        self.set_configs.emit(self.configs.with(id, config));
    }

    /// A new, empty surface, answering the identifier it was given so the caller
    /// can open the window showing it.
    /// Whether there is a surface by this name at all.
    pub(crate) fn exists(&self, id: SurfaceId) -> bool {
        self.configs.ids().contains(&id)
    }

    /// One surface's arrangement as it is stored, which is what is handed to
    /// another session; see [`crate::components::MixView::encode`], which this
    /// is the twin of.
    #[inline]
    pub(crate) fn encode(&self, id: SurfaceId) -> Option<api::Value> {
        self.configs.encode(id)
    }

    pub(crate) fn add_surface(&self) -> SurfaceId {
        let id = self.configs.new_id();
        self.set_configs
            .emit(self.configs.with(id, SurfaceConfig::default()));
        id
    }

    /// Forget one surface entirely.
    pub(crate) fn remove_surface(&self, id: SurfaceId) {
        self.set_configs.emit(self.configs.without(id));
        self.set_editing(id, false);
    }

    /// Put one control on one surface, in the first free square.
    pub(crate) fn add_control(&self, id: SurfaceId, address: ControlAddress) {
        self.set_config(id, self.configs.get(id).with_control(address));
    }

    /// Take one control off whichever surface holds it, if any does.
    pub(crate) fn remove_control(&self, id: SurfaceId, address: ControlAddress) {
        let config = self.configs.get(id);

        let Some(index) = config.find(address) else {
            return;
        };

        self.set_config(id, config.without_cell(index));
    }

    /// Which surfaces already hold this control, so the menu can offer to take
    /// it off rather than to put it on again.
    pub(crate) fn holding(&self, address: ControlAddress) -> Vec<SurfaceId> {
        self.configs
            .ids()
            .into_iter()
            .filter(|&id| self.configs.get(id).find(address).is_some())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use api::{Direction, PortId};

    use api::ValueExt;

    use super::{
        Cell, DEFAULT_COLUMNS, DEFAULT_ROWS, StoredSurface, SurfaceConfig, SurfaceConfigs,
        SurfaceId,
    };
    use crate::components::{ControlAddress, StripControl, Widget};
    use api::ControlStrip;

    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what livemix left behind and what this has to go on
    /// reading — a value built in Rust would only ever test this build against
    /// itself.
    fn stored(json: &str) -> api::Value {
        api::value_from_json(json).expect("a payload is JSON")
    }

    fn gain(port: u64) -> ControlAddress {
        ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(port),
            },
            control: StripControl::Gain,
        }
    }

    /// A control worth one square, where a gain is worth two rows. Half of what
    /// is asserted below is about *where* things land, and a fader landing at
    /// its own size is the other half.
    fn mute(port: u64) -> ControlAddress {
        ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(port),
            },
            control: StripControl::Mute,
        }
    }

    /// A fixed identifier rather than [`SurfaceConfigs::new_id`], which draws
    /// from `Math.random` and so exists only in a browser. What it answers is
    /// covered where it can be: `crates/e2e`.
    fn id() -> SurfaceId {
        SurfaceId::new(0x1f)
    }

    /// **A colour nobody chose is not stored, and is still a colour.**
    #[test]
    fn an_unchosen_colour_is_the_identifiers_own() {
        let configs = SurfaceConfigs::default().with(id(), SurfaceConfig::default());
        let payload = configs.encode(id()).expect("encodes");

        let json = payload.to_json().expect("a payload is JSON");

        assert!(
            !json.contains("color"),
            "a colour nobody chose was written down: {json}"
        );

        assert_ne!(api::Style::seeded(id().get()).color, api::Color::EMPTY);

        assert_ne!(
            api::Style::seeded(id().get()).color,
            api::Style::seeded(SurfaceId::new(0x20).get()).color
        );
    }

    /// A colour somebody *did* choose survives the round trip, and beats the
    /// derived one.
    #[test]
    fn a_chosen_colour_is_stored_and_read_back() {
        let chosen = api::Color::new(0x12, 0x34, 0x56, 0xff);
        let config = SurfaceConfig::default().with_color(chosen);
        let configs = SurfaceConfigs::default().with(id(), config);
        let payload = configs.encode(id()).expect("encodes");

        assert_eq!(
            SurfaceConfigs::decode(&payload).map(|c| c.color),
            Some(chosen)
        );
    }

    #[test]
    fn a_surface_round_trips_through_its_payload() {
        let config = SurfaceConfig::default()
            .with_name("Monitors".to_owned())
            .with_rows(3)
            .with_control(gain(1))
            .with_control(gain(2))
            .with_widget(1, Some(Widget::Knob));

        let configs = SurfaceConfigs::default().with(id(), config);
        let payload = configs.encode(id()).expect("encodes");

        assert_eq!(SurfaceConfigs::decode(&payload), Some(configs.get(id())));
    }

    /// Every key in a stored payload is kebab-case, spelled by the container so
    /// the first multi-word field is not a decision anybody has to remember.
    #[test]
    fn a_stored_payload_is_kebab_case() {
        let config = SurfaceConfig::default().with_control(gain(1));
        let configs = SurfaceConfigs::default().with(id(), config);
        let payload = configs
            .encode(id())
            .and_then(|value| value.to_json())
            .expect("encodes");

        assert!(!payload.contains('_'), "{payload}");
    }

    /// A default surface says almost nothing, which is what makes the raw
    /// settings page readable: a row is what somebody changed.
    #[test]
    fn an_untouched_surface_stores_only_its_version() {
        let configs = SurfaceConfigs::default().with(id(), SurfaceConfig::default());
        let payload = configs
            .encode(id())
            .and_then(|value| value.to_json())
            .expect("encodes");

        assert_eq!(payload, r#"{"version":2}"#);
    }

    /// A control this build cannot name takes its own cell and nothing else; a
    /// *widget* it cannot name keeps the cell and falls back to the default,
    /// because the control is still perfectly drawable.
    #[test]
    fn an_unreadable_cell_is_dropped_but_an_unknown_widget_is_not() {
        let payload = r#"{
            "version": 2,
            "cells": [
                { "address": "in:1/gain" },
                { "address": "nonesuch:9/gain" },
                { "address": "in:2/mute", "widget": "holograph" }
            ]
        }"#;

        let config = SurfaceConfigs::decode(&stored(payload)).expect("decodes");

        assert_eq!(config.cells.len(), 2);
        assert_eq!(config.cells[0].address, gain(1));
        assert_eq!(config.cells[1].widget, None);
        assert_eq!(config.cells[1].widget(), Widget::Toggle);
    }

    /// A payload from a version this build does not know reads as nothing at
    /// all, never as a half-read surface — and a row that is not a payload of
    /// this shape at all reads the same way.
    #[test]
    fn a_wrong_version_is_refused() {
        assert_eq!(SurfaceConfigs::decode(&stored(r#"{"version":99}"#)), None);
        assert_eq!(SurfaceConfigs::decode(&stored(r#""not a surface""#)), None);
        assert!(api::value_from_json("not json").is_none());
    }

    #[test]
    fn surfaces_from_before_solo_safe_removal_are_dropped_whole() {
        let config = SurfaceConfig::default().with_control(gain(1));
        let configs = SurfaceConfigs::default().with(id(), config);
        let value = configs.encode(id()).expect("encodes");
        assert_eq!(SurfaceConfigs::decode(&value), Some(configs.get(id())));
        let mut payload: StoredSurface = value.decode().expect("stored surface");
        payload.version = 1;
        assert_eq!(
            SurfaceConfigs::decode(&api::value_of(&payload).unwrap()),
            None
        );
    }

    /// Controls land one after another across the grid, and one already on the
    /// surface is not added a second time.
    #[test]
    fn controls_fill_the_grid_and_do_not_repeat() {
        let config = SurfaceConfig::default()
            .with_control(gain(1))
            .with_control(gain(2))
            .with_control(gain(1));

        assert_eq!(config.cells.len(), 2);
        assert_eq!((config.cells[0].col, config.cells[0].row), (0, 0));
        assert_eq!((config.cells[1].col, config.cells[1].row), (1, 0));
    }

    /// A grid with two controls in one square has no rendering, so a move onto
    /// an occupied square leaves everything where it was.
    #[test]
    fn a_move_onto_another_cell_is_refused() {
        let config = SurfaceConfig::default()
            .with_control(gain(1))
            .with_control(gain(2));

        assert_eq!(config.moved(0, 1, 0), config);

        let moved = config.moved(0, 3, 2);
        assert_eq!((moved.cells[0].col, moved.cells[0].row), (3, 2));

        assert_eq!(config.moved(0, 0, 0), config);

        assert_eq!(config.moved(0, 0, DEFAULT_ROWS), config);
    }

    /// Resizing is bounded the same way, and off an edge is as refused as onto a
    /// neighbour.
    #[test]
    fn a_resize_is_bounded_by_the_grid_and_its_neighbours() {
        let config = SurfaceConfig::default().with_control(gain(1));

        assert_eq!(config.resized(0, 2, 2).cells[0].w, 2);
        assert_eq!(config.resized(0, 2, 2).cells[0].h, 2);
        assert_eq!(config.resized(0, DEFAULT_COLUMNS + 1, 1), config);
        assert_eq!(config.resized(0, 1, DEFAULT_ROWS + 1), config);
        assert_eq!(config.resized(0, 0, 0).cells[0].w, 1);
    }

    /// How many rows a surface reads in is a choice, and the *fewest* it draws
    /// rather than a cap on what is on it.
    #[test]
    fn the_rows_are_a_floor_and_not_a_cap() {
        let config = SurfaceConfig::default().with_control(gain(1)).with_rows(2);

        assert_eq!(config.rows(), 2);

        let hanging = SurfaceConfig::default()
            .with_control(mute(1))
            .moved(0, 0, 3)
            .with_rows(2);

        assert_eq!(hanging.rows, 2);
        assert_eq!(hanging.rows(), 4);

        assert_eq!(hanging.moved(0, 0, 1).rows(), 2);
    }

    /// Narrowing a surface pulls its cells back inside rather than dropping
    /// them: this is a surface being tidied, not one being emptied.
    #[test]
    fn narrowing_pulls_cells_back_inside() {
        let config = SurfaceConfig::default()
            .with_control(gain(1))
            .moved(0, 6, 0)
            .with_columns(4);

        assert_eq!(config.columns, 4);
        assert!(config.cells[0].col + config.cells[0].w <= 4);
    }

    /// A surface grows downwards when its rows are full, because that is the
    /// only direction it can grow in.
    #[test]
    fn a_full_surface_grows_a_row() {
        let mut config = SurfaceConfig::default();
        let squares = DEFAULT_COLUMNS * config.rows();

        for port in 0..squares as u64 {
            config = config.with_control(mute(port + 1));
        }

        assert_eq!(
            config.place(&Cell::new(mute(0), 0, 0)),
            (0, squares / DEFAULT_COLUMNS)
        );

        let grown = config.with_control(mute(squares as u64 + 1));
        assert_eq!(grown.rows, DEFAULT_ROWS + 1);
    }

    /// A control lands at the size its own widget is worth: a fader two rows
    /// tall, everything else a square. A fader one square long is a throw
    /// nobody can read or set, and the surface has no way of knowing that —
    /// only the control does.
    #[test]
    fn a_fader_lands_two_rows_tall() {
        let config = SurfaceConfig::default()
            .with_control(gain(1))
            .with_control(mute(2));

        assert_eq!((config.cells[0].w, config.cells[0].h), (1, 2));
        assert_eq!((config.cells[1].w, config.cells[1].h), (1, 1));

        assert_eq!((config.cells[1].col, config.cells[1].row), (1, 0));

        let short = SurfaceConfig::default().with_rows(1).with_control(gain(1));

        assert_eq!(short.cells[0].h, 1);
        assert_eq!(short.rows(), 1);
    }

    /// A second fixed identifier, for the claim that needs two surfaces.
    fn other() -> SurfaceId {
        SurfaceId::new(0x2f)
    }

    /// **How a control is drawn is one cell's own.** The same control on two
    /// surfaces is one control and two cells, so dressing it on one has to
    /// leave the other exactly as it was — which is what a widget living on the
    /// cell rather than on the control is for.
    #[test]
    fn a_widget_is_one_surfaces_own() {
        let both = SurfaceConfigs::default()
            .with(id(), SurfaceConfig::default().with_control(gain(1)))
            .with(other(), SurfaceConfig::default().with_control(gain(1)));

        let dressed = both.with(id(), both.get(id()).with_widget(0, Some(Widget::Knob)));

        assert_eq!(dressed.get(id()).cells[0].widget(), Widget::Knob);
        assert_eq!(dressed.get(other()).cells[0].widget(), Widget::Fader);
    }

    /// A cell takes the room the widget it is told to wear is read in: a fader
    /// down two squares, a slider across two, and everything else one. Where the
    /// grid has no room the face still changes and the box does not.
    #[test]
    fn a_cell_takes_the_room_its_widget_is_read_in() {
        let config = SurfaceConfig::default().with_control(gain(1));

        assert_eq!((config.cells[0].w, config.cells[0].h), (1, 2));

        let slid = config.with_widget(0, Some(Widget::Slider));
        assert_eq!((slid.cells[0].w, slid.cells[0].h), (2, 1));

        let read = slid.with_widget(0, Some(Widget::Readout));
        assert_eq!((read.cells[0].w, read.cells[0].h), (1, 1));

        let back = read.with_widget(0, None);
        assert_eq!(back.cells[0].widget(), Widget::Fader);
        assert_eq!((back.cells[0].w, back.cells[0].h), (1, 2));

        let narrow = SurfaceConfig::default()
            .with_columns(1)
            .with_control(gain(1))
            .with_widget(0, Some(Widget::Slider));

        assert_eq!(narrow.cells[0].widget(), Widget::Slider);
        assert_eq!((narrow.cells[0].w, narrow.cells[0].h), (1, 2));
    }

    #[test]
    fn a_cell_reports_where_it_sits() {
        let cell = Cell {
            col: 2,
            row: 1,
            w: 2,
            h: 2,
            ..Cell::new(gain(1), 2, 1)
        };

        assert!(cell.covers(3, 2));
        assert!(!cell.covers(4, 2));
        assert!(!cell.covers(2, 3));
    }
}
