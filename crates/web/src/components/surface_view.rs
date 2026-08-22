//! What one control surface holds, and how the set of them is stored.
//!
//! A direct copy of [`crate::components::MixConfigs`]'s shape, deliberately: a
//! surface is the same kind of thing a mixer view is — a stored arrangement of
//! the session's, named by a random identifier, one row each — so it is stored
//! the same way, and anything learned about one applies to the other.
//!
//! A **cell** is a live reference to a control that lives somewhere else, at a
//! place on a grid. It holds no value of its own: what it draws it reads from
//! the model through [`ControlAddress`], and what it changes it writes there.
//! That is the whole point of the surface — a fader on it and the fader on the
//! strip it was taken from are one fader, not two showing the same number.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::ValueExt;
use musli::{Decode, Encode};
use yew::prelude::*;

use crate::components::{ControlAddress, Widget};
use crate::l10n::L10n;
use crate::stored::is_default;

/// A stored surface read at a version this build does not know reads as no
/// surface at all rather than as a half-read one; see [`SurfaceConfigs::decode`].
const SURFACE_VERSION: u32 = 1;

/// How many columns a surface has until somebody says otherwise.
///
/// Eight, because that is the width a run of channel strips is read in on every
/// desk there has ever been, and a surface is most often a handful of faders
/// with their mutes under them.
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
    /// Zero-based, as the model counts. CSS grid counts from one, and that
    /// conversion happens in exactly one place; see `components::surface`.
    pub(crate) col: usize,
    pub(crate) row: usize,
    pub(crate) w: usize,
    pub(crate) h: usize,
    /// What this cell draws the control as, or `None` to take the control's own
    /// default — which is what a cell nobody has restyled means, and why it is
    /// an absence rather than a copy of the default.
    pub(crate) widget: Option<Widget>,
}

impl Cell {
    /// A new cell for one control, at the size that control's own widget is
    /// worth ([`Widget::span`]) rather than at one square.
    ///
    /// A fader lands two rows tall because a fader one square long is a throw
    /// nobody can read or set, and the surface it is landing on has no way of
    /// knowing that — only the control does. Stored the same as any other size,
    /// so it is a starting point and not a rule: the cell is dragged to whatever
    /// suits from there.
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

/// **The colour a surface nobody has coloured is drawn in**, worked out from its
/// own identifier.
///
/// A [`SurfaceId`] is already a random `u64` ([`SurfaceConfigs::new_id`]), so
/// there is nothing to draw and nothing to store: the randomness a colour wants
/// is randomness the surface already has. A colour *derived* from the identity
/// is also stable in the one way a stored one would not be — it survives a
/// payload this build cannot read, and two browsers looking at one session agree
/// about it without either having written anything down.
///
/// The mixing step is a 64-bit Fibonacci hash. Identifiers are random, so the
/// low bits alone would do; multiplying by the golden ratio and taking the top
/// bits is what makes the *sequence* spread — two surfaces made a moment apart
/// still land far away from each other on the wheel, which is the whole point.
///
/// Fully saturated and mid-light, so one colour reads on either desk: the
/// swatches are small, and a pale one is a grey dot on a light panel while a deep
/// one is a hole on a dark one.
fn auto_color(id: SurfaceId) -> api::Color {
    const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

    let hue = (id.get().wrapping_mul(GOLDEN) >> 40) % 360;
    hsl(hue as f64, 0.62, 0.55)
}

/// HSL to the colour everything else here is said in.
///
/// Written out because it is four lines and one dependency fewer, and because
/// what is wanted is one point on the wheel rather than a colour space: every
/// call has the same saturation and lightness and differs only in the hue.
fn hsl(hue: f64, saturation: f64, lightness: f64) -> api::Color {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue / 60.0;
    let second = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let base = lightness - chroma / 2.0;

    let (r, g, b) = match sector as u32 {
        0 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };

    let byte = |v: f64| ((v + base) * 255.0).round().clamp(0.0, 255.0) as u8;

    api::Color::new(byte(r), byte(g), byte(b), 0xff)
}

/// One control surface: what it is called, how wide it is, and what is on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SurfaceConfig {
    pub(crate) name: String,
    /// What this surface is drawn in wherever it is *named* — the rows of the
    /// control menu, the Surfaces page, the glyph on its own tab.
    ///
    /// [`api::Color::EMPTY`] is the never-chosen sentinel every other colour in
    /// livemix uses, and here it does more than mean "unstyled": it means the
    /// colour is [`auto_color`]'s, worked out from the identifier. So a surface
    /// has a colour from the moment it exists, which is what makes a run of
    /// untitled ones tellable apart at all — the complaint this answers is that
    /// three of them read *Surface*, *Surface*, *Surface* in the one menu that
    /// puts a control on one.
    pub(crate) color: api::Color,
    pub(crate) columns: usize,
    /// How many rows the surface reads in, which is the fewest it draws rather
    /// than a cap on what is on it. See [`Self::rows`].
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
    ///
    /// This *was* derived from the cells alone, on the argument that a stored
    /// count would be a second answer to a question they already answered. What
    /// that missed is that the rows are what says how *tall a square is*, and a
    /// square is what a control has to live in: a fader wants two or three of
    /// them where a knob wants one, so how many rows a surface reads in is
    /// exactly the question the columns already were.
    ///
    /// It is a floor rather than a cap, which is the one place the two axes
    /// differ, and they differ because the surface does: it grows downwards and
    /// never sideways (see [`Self::place`]). So a stated number smaller than
    /// what is on the surface leaves the surface as tall as its contents rather
    /// than pulling cells on top of one another to obey — and it takes effect on
    /// its own the moment whatever was hanging below is moved up.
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
    ///
    /// Bounded by what is *drawn* rather than by what was asked for, so every
    /// square somebody can see is a square they can drop into.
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
    ///
    /// A rectangle and not a square, because a cell arrives at the size its
    /// control is worth: a fader is two rows tall the moment it lands, and
    /// looking for one free square would put it half underneath whatever was in
    /// the row below.
    ///
    /// A surface with nowhere for it grows downwards, which is the only
    /// direction it can grow in: the columns are a choice somebody made, and so
    /// — from below — are the rows. A control the menu was asked for and that
    /// nothing drew would be worse than a surface a row taller than it was told
    /// to be.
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
    ///
    /// A control already on the surface is not added twice: two cells for one
    /// fader is two of the same control side by side, which is a surface saying
    /// something twice rather than saying two things.
    pub(crate) fn with_control(&self, address: ControlAddress) -> Self {
        if self.find(address).is_some() {
            return self.clone();
        }

        let mut cell = Cell::new(address, 0, 0);

        // Never taller than the surface it is landing on. A control arriving at
        // the size its kind is worth is worth less than a surface that grew rows
        // nobody asked for to hold it — and on a two-row surface a fader two
        // rows tall is what was asked for anyway.
        cell.h = cell.h.min(self.rows());

        let (col, row) = self.place(&cell);
        cell.col = col;
        cell.row = row;

        let mut next = self.clone();

        // The stated number follows the surface down, but only where there was
        // nowhere to put this control without rows that did not exist: it is a
        // choice now, and one quietly disagreeing with what is drawn is a
        // setting nobody could trust — while one raised by a control landing in
        // a row something else was already hanging in would be a number nobody
        // asked for either.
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
    pub(crate) fn with_widget(&self, index: usize, widget: Option<Widget>) -> Self {
        let mut next = self.clone();

        if let Some(cell) = next.cells.get_mut(index) {
            cell.widget = widget;
        }

        next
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
    ///
    /// Nothing is moved, unlike [`Self::with_columns`] — and the asymmetry is
    /// the one [`Self::rows`] states: a number smaller than what is on the
    /// surface is a floor the contents beat, so it takes effect as whatever is
    /// hanging below is moved up rather than by pulling cells on top of one
    /// another to obey at once. Sideways there is nowhere to spill to, which is
    /// why that direction is a cap and this one is not.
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
            // What was *asked for*, never `rows()`: writing back the number the
            // contents forced would make the next control added the reason the
            // surface can never be short again.
            rows: self.rows,
            cells: self
                .cells
                .iter()
                .map(|cell| StoredCell {
                    address: cell.address.to_token(),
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
                        // A control this build has no name for takes its cell
                        // with it, because there is nothing left to draw. A
                        // *widget* it has no name for does not: the control is
                        // still there, and it falls back to its own default.
                        address: ControlAddress::from_token(&cell.address)?,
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
///
/// `kebab-case` on the container rather than field by field, so a multi-word
/// field added later is spelled like the ones beside it without anybody having
/// to remember; every field defaulted and skipped when it is the default, so a
/// row says what somebody changed and can be read by eye on the raw settings
/// page. Where a default is not `Default::default()` — the columns, and a cell's
/// width and height — both halves are written together, which is the rule
/// [`crate::stored`] states and the trap it exists to close.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredSurface {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    name: String,
    /// Added without a version bump, for the reason `rows` below was: a payload
    /// written before it existed has none, reads as [`api::Color::EMPTY`], and
    /// that is exactly the surface [`auto_color`] answers for. There is nothing
    /// an older build could read wrongly either — it did not read this field and
    /// drew no colour at all, which is the state it is already in.
    #[musli(default, skip_encoding_if = is_default)]
    color: api::Color,
    #[musli(default = default_columns, skip_encoding_if = is_default_columns)]
    columns: usize,
    /// Added after the fact and deliberately without a version bump: a payload
    /// written before it existed has no row count, reads as [`DEFAULT_ROWS`],
    /// and [`DEFAULT_ROWS`] is exactly what such a surface already drew. There
    /// is nothing for an older build to read wrongly either, since it derived
    /// this number and will go on deriving it.
    #[musli(default = default_rows, skip_encoding_if = is_default_rows)]
    rows: usize,
    #[musli(default, skip_encoding_if = is_default)]
    cells: Vec<StoredCell>,
}

// `PartialEq` because the surface's own `cells` field is skipped when it is the
// default, and `is_default` compares — one predicate for every field, which is
// what stops a field being spelled with the wrong one and quietly written.
#[derive(Debug, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredCell {
    /// The one field with nothing sensible to default to: a cell naming no
    /// control is not a cell. See [`ControlAddress::to_token`].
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
    // There is no one key these are stored under: each surface is
    // `surface[<id>]`, and `api::surface_key` is where that is spelled.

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
    ///
    /// One surface rather than all of them, for the reason a mixer's row is one
    /// mixer: moving a cell writes that surface and announces that surface, and
    /// a surface this build cannot read costs that surface rather than every
    /// surface the session has.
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
///
/// Handed down as a context rather than threaded through props, because it is
/// the *cells* that read it — a cell is told which control it is and asks this
/// for the rest, which is what lets it be told only that.
#[derive(Clone, PartialEq)]
pub(crate) struct SurfaceView {
    configs: Rc<SurfaceConfigs>,
    /// Which surfaces are being arranged rather than worked.
    ///
    /// A set rather than one answer, because the pencil is in one window's
    /// titlebar and what it guards is the arrangement under that titlebar: one
    /// press unlocking every surface would arm exactly the ones nobody was
    /// looking at. Transient, and deliberately never stored — a mode that
    /// outlives the session it was needed in is a mode nobody remembers turning
    /// on.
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
    ///
    /// The stored colour, or the one the identifier gives it. Resolved here and
    /// nowhere else, so a swatch in the control menu, a row on the Surfaces page
    /// and the glyph on the surface's own tab cannot come to disagree.
    pub(crate) fn color_of(&self, id: SurfaceId) -> api::Color {
        let stored = self.configs.get(id).color;

        if stored != api::Color::EMPTY {
            return stored;
        }

        auto_color(id)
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
    ///
    /// Off by default, and more plainly warranted here than on a mixer: every
    /// cell *is* a live control, so a press on a fader is either a fader move or
    /// a cell move and cannot be both. The lock is what tells them apart.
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
    ///
    /// Asked of the *stored* set rather than of what is on screen: a surface
    /// that is not open is still a surface, which is the whole of what closing
    /// one now means.
    pub(crate) fn exists(&self, id: SurfaceId) -> bool {
        self.configs.ids().contains(&id)
    }

    pub(crate) fn add_surface(&self) -> SurfaceId {
        let id = self.configs.new_id();
        self.set_configs
            .emit(self.configs.with(id, SurfaceConfig::default()));
        id
    }

    /// Forget one surface entirely.
    ///
    /// Both halves, for the reason [`crate::components::MixView::remove_view`]
    /// takes both: the stored row goes on its own, and the transient lock does
    /// not — a surface removed while unlocked would leave its identifier in that
    /// set for as long as the page is up.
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
        Cell, DEFAULT_COLUMNS, DEFAULT_ROWS, SurfaceConfig, SurfaceConfigs, SurfaceId, auto_color,
    };
    use crate::components::{ControlAddress, StripControl, StripTarget, Widget};

    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what livemix left behind and what this has to go on
    /// reading — a value built in Rust would only ever test this build against
    /// itself.
    fn stored(json: &str) -> api::Value {
        api::value_from_json(json).expect("a payload is JSON")
    }

    fn gain(port: u64) -> ControlAddress {
        ControlAddress::Strip(
            StripTarget::Port(Direction::Input, PortId::new(port)),
            StripControl::Gain,
        )
    }

    /// A control worth one square, where a gain is worth two rows. Half of what
    /// is asserted below is about *where* things land, and a fader landing at
    /// its own size is the other half.
    fn mute(port: u64) -> ControlAddress {
        ControlAddress::Strip(
            StripTarget::Port(Direction::Input, PortId::new(port)),
            StripControl::Mute,
        )
    }

    /// A fixed identifier rather than [`SurfaceConfigs::new_id`], which draws
    /// from `Math.random` and so exists only in a browser. What it answers is
    /// covered where it can be: `crates/e2e`.
    fn id() -> SurfaceId {
        SurfaceId::new(0x1f)
    }

    /// **A colour nobody chose is not stored, and is still a colour.**
    ///
    /// The two halves of what makes a run of untitled surfaces legible: nothing
    /// is written down for a surface whose colour was never set — so a payload
    /// says what somebody changed, and one written before surfaces had colours
    /// at all reads exactly as one that was never coloured — and a surface has
    /// one all the same, worked out from its own identifier.
    #[test]
    fn an_unchosen_colour_is_the_identifiers_own() {
        let configs = SurfaceConfigs::default().with(id(), SurfaceConfig::default());
        let payload = configs.encode(id()).expect("encodes");

        let json = payload.to_json().expect("a payload is JSON");

        assert!(
            !json.contains("color"),
            "a colour nobody chose was written down: {json}"
        );

        // Distinct from `EMPTY`, which is what the row holds: an identifier with
        // no colour against it still draws as something.
        assert_ne!(auto_color(id()), api::Color::EMPTY);

        // And it is the identifier's, not the position's: two surfaces made one
        // after the other are the case the whole colour exists for.
        assert_ne!(auto_color(id()), auto_color(SurfaceId::new(0x20)));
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

        assert_eq!(payload, r#"{"version":1}"#);
    }

    /// A control this build cannot name takes its own cell and nothing else; a
    /// *widget* it cannot name keeps the cell and falls back to the default,
    /// because the control is still perfectly drawable.
    #[test]
    fn an_unreadable_cell_is_dropped_but_an_unknown_widget_is_not() {
        let payload = r#"{
            "version": 1,
            "cells": [
                { "address": "pi:1/gain" },
                { "address": "nonesuch:9/gain" },
                { "address": "pi:2/mute", "widget": "holograph" }
            ]
        }"#;

        let config = SurfaceConfigs::decode(&stored(payload)).expect("decodes");

        assert_eq!(config.cells.len(), 2);
        assert_eq!(config.cells[0].address, gain(1));
        assert_eq!(config.cells[1].widget, None);
        // Not the stored word, but the control's own answer.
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

        // Onto its neighbour: refused.
        assert_eq!(config.moved(0, 1, 0), config);

        // Onto free ground: taken.
        let moved = config.moved(0, 3, 2);
        assert_eq!((moved.cells[0].col, moved.cells[0].row), (3, 2));

        // A cell may always be moved to where it already is.
        assert_eq!(config.moved(0, 0, 0), config);

        // Below the last row is as refused as on top of a neighbour: what is
        // drawn is the whole of what can be dropped into.
        assert_eq!(config.moved(0, 0, DEFAULT_ROWS), config);
    }

    /// Resizing is bounded the same way, and off an edge is as refused as onto a
    /// neighbour.
    #[test]
    fn a_resize_is_bounded_by_the_grid_and_its_neighbours() {
        let config = SurfaceConfig::default().with_control(gain(1));

        // Two squares by two — a fader wants the height where the knobs beside
        // it want one square, which is the whole reason a cell is resized.
        assert_eq!(config.resized(0, 2, 2).cells[0].w, 2);
        assert_eq!(config.resized(0, 2, 2).cells[0].h, 2);
        // Wider than the surface has columns.
        assert_eq!(config.resized(0, DEFAULT_COLUMNS + 1, 1), config);
        // Taller than it has rows.
        assert_eq!(config.resized(0, 1, DEFAULT_ROWS + 1), config);
        // Never smaller than one square.
        assert_eq!(config.resized(0, 0, 0).cells[0].w, 1);
    }

    /// How many rows a surface reads in is a choice, and the *fewest* it draws
    /// rather than a cap on what is on it.
    ///
    /// The rows are what say how tall one square is, which is what a fader has
    /// to live in — so this is the number reached for when a fader on a surface
    /// is a stub. A number smaller than what is already there leaves the surface
    /// as tall as its contents instead of pulling cells on top of one another to
    /// obey, and takes effect on its own as they are moved up.
    #[test]
    fn the_rows_are_a_floor_and_not_a_cap() {
        let config = SurfaceConfig::default().with_control(gain(1)).with_rows(2);

        assert_eq!(config.rows(), 2);

        // A cell hanging below the stated rows holds the surface open — and the
        // number asked for is still the number asked for, which is what the
        // picker is lit from.
        let hanging = SurfaceConfig::default()
            .with_control(mute(1))
            .moved(0, 0, 3)
            .with_rows(2);

        assert_eq!(hanging.rows, 2);
        assert_eq!(hanging.rows(), 4);

        // Obeyed again the moment that cell comes back up.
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
    ///
    /// Switches, which are one square each: what is being counted here is the
    /// growing, and faders landing two rows tall would be counting that instead.
    #[test]
    fn a_full_surface_grows_a_row() {
        let mut config = SurfaceConfig::default();
        let squares = DEFAULT_COLUMNS * config.rows();

        for port in 0..squares as u64 {
            config = config.with_control(mute(port + 1));
        }

        // Every square of the starting grid is taken, so the next one is the
        // first of a row that did not exist a moment ago.
        assert_eq!(
            config.place(&Cell::new(mute(0), 0, 0)),
            (0, squares / DEFAULT_COLUMNS)
        );

        // And the stated number follows it down, because that number is a
        // choice now: one quietly disagreeing with what is drawn would be a
        // setting nobody could trust.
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

        // And it is *placed* as the rectangle it is: the switch beside it takes
        // the next column rather than the square below, which is half of what
        // the fader is standing on.
        assert_eq!((config.cells[1].col, config.cells[1].row), (1, 0));

        // Never taller than the surface it lands on, which would be a surface
        // growing rows nobody asked for to hold one control.
        let short = SurfaceConfig::default().with_rows(1).with_control(gain(1));

        assert_eq!(short.cells[0].h, 1);
        assert_eq!(short.rows(), 1);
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
