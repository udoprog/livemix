//! What a strip draws under its name band, how it is stored, and the templates
//! a strip can borrow instead of saying it itself.

use std::collections::BTreeMap;
use std::rc::Rc;

use api::{StripTemplateId, ValueExt};
use musli::{Decode, Encode};
use yew::prelude::*;

use crate::stored::is_default;

/// A stored layout read at a version this build does not know reads as no
/// layout at all rather than as a half-read one, the way a surface does; see
/// [`StripLayoutConfig::decode`].
const LAYOUT_VERSION: u32 = 1;

/// As many rows and as many columns in one row as a strip is drawable at. A
/// bound rather than a taste: the geometry is stored, and a row arriving with a
/// thousand columns in it is a browser that stops answering while it lays them
/// out.
pub(crate) const MAX_ROWS: usize = 16;
pub(crate) const MAX_COLUMNS: usize = 8;

/// One part of a strip a layout can stand in a cell.
///
/// The name band is deliberately not one of these: it is how the strip's own
/// menu is reached, so it stands above the layout rather than in it, and a
/// strip whose layout was empty would otherwise have nothing to right-click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum StripWidget {
    Link,
    Taps,
    Chain,
    Switches,
    Arm,
    Polarity,
    Trim,
    Balance,
    Fader,
    Analyze,
}

impl StripWidget {
    /// Every widget there is, in the order the picker offers them, which is the
    /// order a strip used to draw them in.
    pub(crate) const ALL: [StripWidget; 10] = [
        StripWidget::Link,
        StripWidget::Taps,
        StripWidget::Chain,
        StripWidget::Switches,
        StripWidget::Arm,
        StripWidget::Polarity,
        StripWidget::Trim,
        StripWidget::Balance,
        StripWidget::Fader,
        StripWidget::Analyze,
    ];

    /// What this widget is written down as.
    pub(crate) fn name(self) -> &'static str {
        match self {
            StripWidget::Link => "link",
            StripWidget::Taps => "taps",
            StripWidget::Chain => "chain",
            StripWidget::Switches => "switches",
            StripWidget::Arm => "arm",
            StripWidget::Polarity => "polarity",
            StripWidget::Trim => "trim",
            StripWidget::Balance => "balance",
            StripWidget::Fader => "fader",
            StripWidget::Analyze => "analyze",
        }
    }

    /// The inverse of [`Self::name`]. A name this build does not know reads as
    /// an empty cell rather than as no layout.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }

    /// The message this widget is named by on the picker.
    pub(crate) fn label(self) -> &'static str {
        match self {
            StripWidget::Link => "strip-widget-link",
            StripWidget::Taps => "strip-widget-taps",
            StripWidget::Chain => "strip-widget-chain",
            StripWidget::Switches => "strip-widget-switches",
            StripWidget::Arm => "strip-widget-arm",
            StripWidget::Polarity => "strip-widget-polarity",
            StripWidget::Trim => "strip-widget-trim",
            StripWidget::Balance => "strip-widget-balance",
            StripWidget::Fader => "strip-widget-fader",
            StripWidget::Analyze => "strip-widget-analyze",
        }
    }

    /// The same glyph the part wears on the strip itself, so a cell is
    /// recognizable from what it will draw.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            StripWidget::Link => "link",
            StripWidget::Taps => "arrows-right-left",
            StripWidget::Chain => "puzzle-piece",
            StripWidget::Switches => "speaker-x-mark",
            StripWidget::Arm => "record-circle",
            StripWidget::Polarity => "ellipsis-horizontal-circle",
            StripWidget::Trim => "adjustments-horizontal",
            StripWidget::Balance => "scale",
            StripWidget::Fader => "adjustments-vertical",
            StripWidget::Analyze => "chart-bar",
        }
    }

    /// How the row holding this widget takes the height left over, which the
    /// stylesheet cannot work out for itself: `fader` is the one preferred
    /// height that may shrink, `fill` is a rail that takes whatever is left,
    /// and everything else stands at what it is.
    pub(crate) fn grow(self) -> Option<&'static str> {
        match self {
            StripWidget::Fader => Some("fader"),
            StripWidget::Chain => Some("fill"),
            _ => None,
        }
    }
}

/// One row of a strip: the columns it is split into, each holding one widget or
/// nothing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LayoutRow {
    cells: Vec<Option<StripWidget>>,
}

impl LayoutRow {
    /// A row of one column holding one widget, which is what a strip's rows all
    /// were before there were columns at all.
    pub(crate) fn of(widget: StripWidget) -> Self {
        Self {
            cells: vec![Some(widget)],
        }
    }

    pub(crate) fn cells(&self) -> &[Option<StripWidget>] {
        &self.cells
    }
}

/// The rows a strip draws, in the order it draws them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StripLayout {
    rows: Vec<LayoutRow>,
}

impl Default for StripLayout {
    fn default() -> Self {
        Self::shipped()
    }
}

impl StripLayout {
    /// The arrangement livemix ships: every part a strip drew before a layout
    /// could be said at all, one to a row, in signal order. The four a strip
    /// only ever reached through its menu are left off it, which is where they
    /// were.
    pub(crate) fn shipped() -> Self {
        Self {
            rows: [
                StripWidget::Link,
                StripWidget::Taps,
                StripWidget::Chain,
                StripWidget::Switches,
                StripWidget::Fader,
                StripWidget::Analyze,
            ]
            .into_iter()
            .map(LayoutRow::of)
            .collect(),
        }
    }

    pub(crate) fn rows(&self) -> &[LayoutRow] {
        &self.rows
    }

    /// The same layout with one more row on the end, holding one empty column
    /// to press.
    pub(crate) fn with_row(&self) -> Self {
        let mut next = self.clone();

        if next.rows.len() < MAX_ROWS {
            next.rows.push(LayoutRow { cells: vec![None] });
        }

        next
    }

    /// The same layout with one more column on the end of one row, which is
    /// what the ghost at the end of that row presses.
    pub(crate) fn with_column(&self, row: usize) -> Self {
        let mut next = self.clone();

        if let Some(row) = next.rows.get_mut(row)
            && row.cells.len() < MAX_COLUMNS
        {
            row.cells.push(None);
        }

        next
    }

    /// The same layout with one cell holding something else, or nothing.
    pub(crate) fn with_widget(&self, row: usize, col: usize, widget: Option<StripWidget>) -> Self {
        let mut next = self.clone();

        if let Some(cell) = next.rows.get_mut(row).and_then(|r| r.cells.get_mut(col)) {
            *cell = widget;
        }

        next
    }

    /// The same layout with one column taken out. A row that loses its last
    /// column goes with it: an empty row draws nothing and can only be pressed
    /// by accident.
    pub(crate) fn without_column(&self, row: usize, col: usize) -> Self {
        let mut next = self.clone();

        let Some(at) = next.rows.get_mut(row) else {
            return next;
        };

        if col < at.cells.len() {
            at.cells.remove(col);
        }

        if at.cells.is_empty() {
            next.rows.remove(row);
        }

        next
    }

    /// The same layout with one row taken out and put back somewhere else,
    /// which is what letting go of a dragged row means. Removing before
    /// inserting is what makes the target index read as the place the row ends
    /// up in rather than the place it displaces.
    pub(crate) fn reordered(&self, from: usize, to: usize) -> Self {
        let mut next = self.clone();

        if from >= next.rows.len() || to >= next.rows.len() {
            return next;
        }

        let row = next.rows.remove(from);
        next.rows.insert(to, row);
        next
    }

    /// The same layout with one row moved by one place, which is how a row is
    /// put where it belongs without a drag.
    pub(crate) fn moved(&self, row: usize, down: bool) -> Self {
        let mut next = self.clone();

        let to = if down { row + 1 } else { row.wrapping_sub(1) };

        if row < next.rows.len() && to < next.rows.len() {
            next.rows.swap(row, to);
        }

        next
    }

    fn to_stored(&self) -> Vec<StoredRow> {
        self.rows
            .iter()
            .map(|row| StoredRow {
                cells: row
                    .cells
                    .iter()
                    .map(|cell| cell.map(|w| w.name().to_owned()).unwrap_or_default())
                    .collect(),
            })
            .collect()
    }

    fn from_stored(rows: Vec<StoredRow>) -> Self {
        Self {
            rows: rows
                .into_iter()
                .take(MAX_ROWS)
                .map(|row| LayoutRow {
                    cells: row
                        .cells
                        .into_iter()
                        .take(MAX_COLUMNS)
                        .map(|name| StripWidget::from_name(&name))
                        .collect(),
                })
                .filter(|row: &LayoutRow| !row.cells.is_empty())
                .collect(),
        }
    }
}

/// Where a strip's layout comes from: a template it borrows, or the rows it
/// says itself.
///
/// The custom rows are kept while a template is in force, so borrowing one is
/// not the same as losing what was there — which is what makes trying a
/// template a thing you can undo by pressing the other answer.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct StripLayoutConfig {
    template: Option<StripTemplateId>,
    custom: StripLayout,
}

impl StripLayoutConfig {
    pub(crate) fn template(&self) -> Option<StripTemplateId> {
        self.template
    }

    pub(crate) fn custom(&self) -> &StripLayout {
        &self.custom
    }

    /// What this strip actually draws: the template's rows where it borrows
    /// one, its own where it does not. A template that is no longer there
    /// leaves the strip on its own rows rather than on nothing.
    pub(crate) fn resolve(&self, templates: &StripTemplates) -> StripLayout {
        match self.template.and_then(|id| templates.get(id)) {
            Some(template) => template.layout.clone(),
            None => self.custom.clone(),
        }
    }

    pub(crate) fn with_template(&self, template: Option<StripTemplateId>) -> Self {
        Self {
            template,
            custom: self.custom.clone(),
        }
    }

    pub(crate) fn with_custom(&self, custom: StripLayout) -> Self {
        Self {
            template: self.template,
            custom,
        }
    }

    /// Read a strip's stored layout back, or `None` for a payload at a version
    /// this build does not know.
    pub(crate) fn decode(value: &api::Value) -> Option<Self> {
        let stored: StoredLayout = value.decode()?;

        if stored.version != LAYOUT_VERSION {
            return None;
        }

        Some(Self {
            template: stored.template.and_then(|id| id.parse().ok()),
            custom: StripLayout::from_stored(stored.rows),
        })
    }

    pub(crate) fn encode(&self) -> Option<api::Value> {
        api::value_of(&StoredLayout {
            version: LAYOUT_VERSION,
            template: self.template.map(|id| id.to_string()),
            rows: self.custom.to_stored(),
        })
    }
}

/// One strip layout the whole desk can borrow: a name to pick it by, and the
/// rows it stands for. It says nothing about a width — a template suits a
/// narrow channel and a wide master alike, and each strip keeps its own.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct StripTemplate {
    pub(crate) name: String,
    pub(crate) layout: StripLayout,
}

impl StripTemplate {
    pub(crate) fn with_name(&self, name: String) -> Self {
        Self {
            name,
            layout: self.layout.clone(),
        }
    }

    pub(crate) fn with_layout(&self, layout: StripLayout) -> Self {
        Self {
            name: self.name.clone(),
            layout,
        }
    }

    fn to_stored(&self) -> StoredTemplate {
        StoredTemplate {
            version: LAYOUT_VERSION,
            name: self.name.clone(),
            rows: self.layout.to_stored(),
        }
    }
}

/// Every strip template the desk has.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct StripTemplates {
    templates: BTreeMap<StripTemplateId, StripTemplate>,
}

impl StripTemplates {
    /// Global rather than per session, because the strip that borrows one is:
    /// a layout is written on the port's own row, which every session reads,
    /// and a template only the session that made it could see would leave that
    /// row naming nothing.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Global;

    pub(crate) fn get(&self, id: StripTemplateId) -> Option<&StripTemplate> {
        self.templates.get(&id)
    }

    /// Every template there is, in a stable order, so a list of them does not
    /// reshuffle itself when one of them is edited.
    pub(crate) fn ids(&self) -> Vec<StripTemplateId> {
        self.templates.keys().copied().collect()
    }

    /// The id a new template takes, drawn at random for the reason
    /// [`crate::components::SurfaceConfigs::new_id`] gives at length.
    pub(crate) fn new_id(&self) -> StripTemplateId {
        loop {
            let id = StripTemplateId::new(crate::ui::random_u64());

            if !id.is_empty() && !self.templates.contains_key(&id) {
                return id;
            }
        }
    }

    pub(crate) fn with(&self, id: StripTemplateId, template: StripTemplate) -> Self {
        let mut next = self.clone();
        next.templates.insert(id, template);
        next
    }

    pub(crate) fn without(&self, id: StripTemplateId) -> Self {
        let mut next = self.clone();
        next.templates.remove(&id);
        next
    }

    pub(crate) fn decode(value: &api::Value) -> Option<StripTemplate> {
        let stored: StoredTemplate = value.decode()?;

        if stored.version != LAYOUT_VERSION {
            return None;
        }

        Some(StripTemplate {
            name: stored.name,
            layout: StripLayout::from_stored(stored.rows),
        })
    }

    pub(crate) fn encode(&self, id: StripTemplateId) -> Option<api::Value> {
        api::value_of(&self.templates.get(&id)?.to_stored())
    }

    pub(crate) fn from_rows(
        rows: impl IntoIterator<Item = (StripTemplateId, StripTemplate)>,
    ) -> Self {
        Self {
            templates: rows.into_iter().collect(),
        }
    }
}

/// One strip's layout, as its keyed row holds it.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredLayout {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    template: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    rows: Vec<StoredRow>,
}

/// One template, as its own global row holds it.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredTemplate {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    name: String,
    #[musli(default, skip_encoding_if = is_default)]
    rows: Vec<StoredRow>,
}

/// A cell holding nothing is written as the empty name, so a row keeps its
/// shape: the columns either side of a gap are where somebody put them.
#[derive(Debug, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredRow {
    #[musli(default, skip_encoding_if = is_default)]
    cells: Vec<String>,
}

/// The templates as everyone else sees them: every stored template, and the one
/// way of changing the set.
#[derive(Clone, PartialEq)]
pub(crate) struct TemplateView {
    templates: Rc<StripTemplates>,
    set: Callback<StripTemplates>,
}

impl TemplateView {
    pub(crate) fn new(templates: Rc<StripTemplates>, set: Callback<StripTemplates>) -> Self {
        Self { templates, set }
    }

    /// Nothing stored, nothing wired - what a component with no provider above
    /// it gets instead of panicking. See `crate::ctx`.
    pub(crate) fn detached() -> Self {
        Self::new(Rc::new(StripTemplates::default()), Callback::noop())
    }

    pub(crate) fn templates(&self) -> &StripTemplates {
        &self.templates
    }

    /// What a template is called on a list, which is a name somebody typed or
    /// the word for one they have not named yet.
    pub(crate) fn name_of(&self, id: StripTemplateId, l10n: &crate::l10n::L10n) -> AttrValue {
        match self.templates.get(id) {
            Some(template) if !template.name.is_empty() => AttrValue::from(template.name.clone()),
            _ => l10n.text("strip-template-untitled"),
        }
    }

    pub(crate) fn set(&self, templates: StripTemplates) {
        self.set.emit(templates);
    }
}
