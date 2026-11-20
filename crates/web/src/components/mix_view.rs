//! What the mixers are showing, and which of them may be rearranged.

use core::fmt;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{BusId, DcaId, Direction, MixId, PortId, SessionId, ValueExt};
use yew::prelude::*;

use crate::Global;
use crate::components::{Flow, controllers};
use crate::ui::direction_icon;

use crate::l10n::Phrases;

/// The page sizes offered, in the order they are offered. [`PAGE_ALL`] first,
/// because a mixer small enough not to need paging is the normal case.
pub(crate) const PAGE_SIZES: &[usize] = &[PAGE_ALL, 4, 8, 12, 16, 24];

/// A page size meaning "however many there are".
pub(crate) const PAGE_ALL: usize = 0;

/// Which mixer a window is showing. Part of the window's identity, so two
/// mixers are two windows and the layout remembers each.
pub(crate) type MixViewId = MixId;

/// The id the mixer a fresh workspace ships with gets, and the one a stored
/// window falls back to when its identifier will not parse.
pub(crate) const FIRST_VIEW: MixViewId = MixViewId::new(1);

/// The run of strips a [`StripKey`] is ordered within. Only strips sharing one
/// can be dropped on each other, and each is paged separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    Ports(Direction),
    Buses,
    Dcas,
}

impl Group {
    /// The icon this run of strips is known by, wherever it is named.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Group::Ports(direction) => direction_icon(direction),
            Group::Buses => "square-3-stack-3d",
            Group::Dcas => "rectangle-group",
        }
    }

    /// The same tokens a [`StripKey`] spells its own kind with, for the reason
    /// [`Feeding`] reuses them: this names one run of strips, and a second
    /// spelling of "the input ports" in one payload is a second thing to keep in
    /// step.
    pub(crate) fn to_token(self) -> &'static str {
        match self {
            Group::Ports(Direction::Input) => "pi",
            Group::Ports(Direction::Output) => "po",
            Group::Buses => "b",
            Group::Dcas => "d",
        }
    }

    /// A token this build does not recognize is dropped, exactly as
    /// [`StripKey::from_token`] drops one: a group added later must not make an
    /// older build refuse the whole arrangement, and a run nothing has turned is
    /// simply showing its first page.
    fn from_token(token: &str) -> Option<Self> {
        Some(match token {
            "pi" => Group::Ports(Direction::Input),
            "po" => Group::Ports(Direction::Output),
            "b" => Group::Buses,
            "d" => Group::Dcas,
            _ => return None,
        })
    }

    /// How long the run this group is ordered within is, counted over exactly
    /// what [`StripKey::index`] counts positions in.
    pub(crate) fn run_len(self, global: &Global) -> usize {
        match self {
            Group::Ports(direction) => {
                let owned = controllers::owned_ports(global);

                global
                    .ports()
                    .borrow()
                    .values()
                    .filter(|p| p.direction == direction && !owned.contains(&p.id))
                    .count()
            }
            Group::Buses => global.buses().borrow().values().count(),
            Group::Dcas => global.dcas().borrow().values().count(),
        }
    }
}

/// What one mixer's inputs section has been given over to, when it has been.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feeding {
    Dca(DcaId),
    Routes(StripKey, Flow),
}

impl Feeding {
    /// The strips *this* one is showing routes for, if it is showing routes at
    /// all.
    pub(crate) fn routes(self) -> Option<(StripKey, Flow)> {
        match self {
            Feeding::Routes(key, flow) => Some((key, flow)),
            Feeding::Dca(_) => None,
        }
    }

    /// The same tokens a [`StripKey`] uses for the same strips, because this
    /// names one of them: the section is showing what feeds *that* strip, or
    /// what rides *that* DCA, and a second spelling of a bus id in one payload
    /// is a second thing to keep in step.
    fn to_token(self) -> String {
        match self {
            Feeding::Dca(id) => StripKey::Dca(id).to_token(),
            Feeding::Routes(key, Flow::Receives) => format!("<{}", key.to_token()),
            Feeding::Routes(key, Flow::Sends) => format!(">{}", key.to_token()),
        }
    }

    /// Anything else answers `None` and the section simply shows the inputs,
    /// which is what an unrecognized token has to read as: a mixer that refused
    /// its whole arrangement over one of these would be losing the hidden strips
    /// to a setting nobody would miss.
    fn from_token(token: &str) -> Option<Self> {
        let (flow, rest) = match token.split_at_checked(1)? {
            ("<", rest) => (Flow::Receives, rest),
            (">", rest) => (Flow::Sends, rest),
            _ => {
                return match StripKey::from_token(token)? {
                    StripKey::Dca(id) => Some(Feeding::Dca(id)),
                    key @ StripKey::Bus(_) => Some(Feeding::Routes(key, Flow::Receives)),
                    StripKey::Port(..) => None,
                };
            }
        };

        match StripKey::from_token(rest)? {
            StripKey::Dca(_) => None,
            key => Some(Feeding::Routes(key, flow)),
        }
    }
}

/// Where a dragged strip would land, and so what a release would mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Landing {
    Strip(StripKey),
    Page(Group, usize),
}

impl Landing {
    /// Whether `source` can actually land here. A strip is only ever ordered
    /// among its own kind, and dropping one where it already stands is not a
    /// move.
    #[inline]
    fn accepts(self, source: StripKey) -> bool {
        match self {
            Landing::Strip(target) => target != source && target.group() == source.group(),
            Landing::Page(group, _) => group == source.group(),
        }
    }
}

/// A strip being dragged across the mixer, and where it would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Drag {
    pub(crate) source: StripKey,
    pub(crate) landing: Option<Landing>,
}

/// One strip, named in a way that survives being written to the database and
/// read back by another browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StripKey {
    Port(Direction, PortId),
    Bus(BusId),
    Dca(DcaId),
}

impl StripKey {
    /// The run this strip is ordered within. Only strips sharing one can be
    /// dropped on each other, and each is paged separately.
    #[inline]
    pub(crate) fn group(&self) -> Group {
        match *self {
            StripKey::Port(direction, _) => Group::Ports(direction),
            StripKey::Bus(_) => Group::Buses,
            StripKey::Dca(_) => Group::Dcas,
        }
    }

    /// Where this strip stands within its own run, counting only the strips it
    /// is ordered against.
    pub(crate) fn index(self, global: &Global) -> Option<usize> {
        match self {
            StripKey::Port(direction, port_id) => {
                let owned = controllers::owned_ports(global);

                global
                    .ports()
                    .borrow()
                    .values()
                    .filter(|p| p.direction == direction && !owned.contains(&p.id))
                    .position(|p| p.id == port_id)
            }
            StripKey::Bus(bus_id) => global
                .buses()
                .borrow()
                .values()
                .position(|b| b.id == bus_id),
            StripKey::Dca(dca_id) => global.dcas().borrow().values().position(|d| d.id == dca_id),
        }
    }

    /// How far this strip has to move to land where `target` stands.
    pub(crate) fn distance_to(self, global: &Global, target: StripKey) -> Option<i32> {
        let source = i32::try_from(self.index(global)?).ok()?;
        let target = i32::try_from(target.index(global)?).ok()?;
        Some(target - source)
    }

    /// Move this strip within its own run, both here and on the server.
    pub(crate) fn reorder(self, global: &Global, delta: i32) {
        match self {
            StripKey::Port(direction, port_id) => global.reorder_port(direction, port_id, delta),
            StripKey::Bus(bus_id) => global.reorder_bus(bus_id, delta),
            StripKey::Dca(dca_id) => global.reorder_dca(dca_id, delta),
        }
    }

    /// Take this strip off the mixer entirely.
    pub(crate) fn remove(self, global: &Global) {
        match self {
            StripKey::Port(direction, port_id) => global.remove_port(direction, port_id),
            StripKey::Bus(bus_id) => global.remove_bus(bus_id),
            StripKey::Dca(dca_id) => global.remove_dca(dca_id),
        }
    }

    /// The spelling [`api::StoredMix`] documents, which a desk import reads to
    /// move a mixer onto the strips it copied.
    pub(crate) fn to_token(self) -> String {
        match self {
            StripKey::Port(Direction::Input, id) => format!("in:{}", id.get()),
            StripKey::Port(Direction::Output, id) => format!("out:{}", id.get()),
            StripKey::Bus(id) => format!("bus:{}", id.get()),
            StripKey::Dca(id) => format!("dca:{}", id.get()),
        }
    }

    /// A token this build does not recognize answers `None` and is dropped:
    /// a strip kind added later must not make an older build refuse the whole
    /// arrangement, and a strip nothing hides is simply shown.
    pub(crate) fn from_token(token: &str) -> Option<Self> {
        let (kind, raw) = token.split_once(':')?;
        let raw = raw.parse::<u64>().ok()?;

        Some(match kind {
            "in" => StripKey::Port(Direction::Input, PortId::new(raw)),
            "out" => StripKey::Port(Direction::Output, PortId::new(raw)),
            "bus" => StripKey::Bus(BusId::new(raw)),
            "dca" => StripKey::Dca(DcaId::new(raw)),
            _ => return None,
        })
    }
}

impl fmt::Display for StripKey {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StripKey::Port(direction, id) => write!(f, "{direction}-{id}"),
            StripKey::Bus(id) => write!(f, "bus-{id}"),
            StripKey::Dca(id) => write!(f, "dca-{id}"),
        }
    }
}

/// Which groups of strips one mixer is showing, which of them it hides, and how
/// many of each at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MixConfig {
    pub(crate) name: String,
    pub(crate) color: api::Color,
    pub(crate) show_inputs: bool,
    pub(crate) show_outputs: bool,
    pub(crate) show_buses: bool,
    pub(crate) show_dcas: bool,
    pub(crate) page_size: usize,
    pub(crate) hidden: BTreeSet<StripKey>,
    pub(crate) feeding: Option<Feeding>,
    pub(crate) pages: BTreeMap<Group, usize>,
    /// Whether a mixer given over to routes shows every strip on the far side,
    /// which is the default, or only the ones with a live route. Filtering
    /// down is the ask; hiding by default was never it. See
    /// [`MixConfig::with_feeding`].
    pub(crate) show_all_routes: bool,
    /// Whether the configuration strip above the strips is shown.
    pub(crate) show_config: bool,
}

impl Default for MixConfig {
    #[inline]
    fn default() -> Self {
        Self {
            name: String::new(),
            color: api::Color::EMPTY,
            show_inputs: true,
            show_outputs: true,
            show_buses: true,
            show_dcas: true,
            page_size: PAGE_ALL,
            hidden: BTreeSet::new(),
            feeding: None,
            pages: BTreeMap::new(),
            show_all_routes: true,
            show_config: true,
        }
    }
}

impl MixConfig {
    /// Whether this view draws `strip` at all when the mixer is locked.
    #[inline]
    pub(crate) fn shows(&self, strip: StripKey) -> bool {
        !self.hidden.contains(&strip)
    }

    /// The same view with one strip hidden, or shown again. Only a departure
    /// from visible is written down; showing it again removes that exception.
    pub(crate) fn with_shown(&self, strip: StripKey, shown: bool) -> Self {
        let mut next = self.clone();

        if shown {
            next.hidden.remove(&strip);
        } else {
            next.hidden.insert(strip);
        }

        next
    }

    /// Which page one run of strips is turned to.
    #[inline]
    pub(crate) fn page(&self, group: Group) -> usize {
        self.pages.get(&group).copied().unwrap_or(0)
    }

    /// The same view with one run turned to `page`.
    pub(crate) fn with_page(&self, group: Group, page: usize) -> Self {
        let mut next = self.clone();

        if page == 0 {
            next.pages.remove(&group);
        } else {
            next.pages.insert(group, page);
        }

        next
    }

    /// The same view aimed at another strip's routes.
    pub(crate) fn with_feeding(&self, feeding: Feeding) -> Self {
        Self {
            feeding: Some(feeding),
            pages: BTreeMap::new(),
            ..self.clone()
        }
    }

    /// The same view with its inputs section given back, showing its own
    /// strips again rather than another strip's routes.
    pub(crate) fn without_feeding(&self) -> Self {
        Self {
            feeding: None,
            pages: BTreeMap::new(),
            ..self.clone()
        }
    }

    /// The same view showing every strip on the far side of its routes, or
    /// only the ones with a live route.
    pub(crate) fn with_show_all_routes(&self, show_all_routes: bool) -> Self {
        Self {
            show_all_routes,
            ..self.clone()
        }
    }

    /// The same mixer in another colour, or back to the one its identifier
    /// gives it ([`api::Color::EMPTY`]).
    pub(crate) fn with_color(&self, color: api::Color) -> Self {
        Self {
            color,
            ..self.clone()
        }
    }

    /// The same view showing `page_size` strips at a time, back at the top of
    /// every run.
    pub(crate) fn with_page_size(&self, page_size: usize) -> Self {
        Self {
            page_size,
            pages: BTreeMap::new(),
            ..self.clone()
        }
    }

    /// How many strips fit on one page of a group of `total`, and how many
    /// pages that makes. One page always, so an empty group still has a page
    /// for its add slot to sit on.
    #[inline]
    pub(crate) fn pages(&self, total: usize) -> usize {
        if self.page_size == PAGE_ALL {
            return 1;
        }

        total.div_ceil(self.page_size).max(1)
    }

    /// The half-open range of a group's strips that page `page` shows.
    pub(crate) fn page_range(&self, page: usize, total: usize) -> (usize, usize) {
        if self.page_size == PAGE_ALL {
            return (0, total);
        }

        let start = (page * self.page_size).min(total);
        let end = (start + self.page_size).min(total);
        (start, end)
    }

    /// The strips one page holds, as they are numbered on the mixer: 1-based,
    /// and the end is what the page actually holds rather than what it has room
    /// for: a page is named after the strips on it, and a last page reading
    /// `9-12` when there are ten of them names two that are not there.
    pub(crate) fn page_label(&self, page: usize, total: usize) -> Option<(usize, usize)> {
        let (start, end) = self.page_range(page, total);

        if start == end {
            return None;
        }

        Some((start + 1, end))
    }

    fn to_stored(&self) -> api::StoredMix {
        api::StoredMix {
            version: api::MIX_VERSION,
            name: self.name.clone(),
            color: self.color,
            show_inputs: self.show_inputs,
            show_outputs: self.show_outputs,
            show_buses: self.show_buses,
            show_dcas: self.show_dcas,
            page_size: self.page_size,
            hidden: self.hidden.iter().map(|k| k.to_token()).collect(),
            feeding: self.feeding.map(|feeding| feeding.to_token()),
            pages: self
                .pages
                .iter()
                .map(|(&group, &page)| (group.to_token().to_owned(), page))
                .collect(),
            show_all_routes: self.show_all_routes,
            show_config: self.show_config,
        }
    }

    fn from_stored(stored: api::StoredMix) -> Self {
        Self {
            name: stored.name,
            color: stored.color,
            show_inputs: stored.show_inputs,
            show_outputs: stored.show_outputs,
            show_buses: stored.show_buses,
            show_dcas: stored.show_dcas,
            page_size: stored.page_size,
            hidden: stored
                .hidden
                .iter()
                .filter_map(|t| StripKey::from_token(t))
                .collect(),
            feeding: stored.feeding.as_deref().and_then(Feeding::from_token),
            pages: stored
                .pages
                .into_iter()
                .filter_map(|(token, page)| Some((Group::from_token(&token)?, page)))
                .collect(),
            show_all_routes: stored.show_all_routes,
            show_config: stored.show_config,
        }
    }
}

/// Every mixer view this session has stored.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct MixConfigs {
    views: BTreeMap<MixViewId, MixConfig>,
}

impl MixConfigs {
    /// Which strips are on show is the whole of what a session is for, so it is
    /// stored per session rather than once for the machine: two people on the
    /// same mixer are expected to be looking at different parts of it.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Session;

    /// One view's settings, or the defaults for a view that is not stored,
    /// which is what a window opened before its settings were written reads,
    /// and what the default view reads on a fresh session.
    pub(crate) fn get(&self, id: MixViewId) -> MixConfig {
        self.views.get(&id).cloned().unwrap_or_default()
    }

    /// Every view there is, in a stable order, so a row of tabs does not
    /// reshuffle itself when one of them is edited.
    pub(crate) fn ids(&self) -> Vec<MixViewId> {
        self.views.keys().copied().collect()
    }

    /// The id a new view takes.
    ///
    /// A mixer without a chosen colour is drawn in the one its id gives it, so
    /// the id is picked among a handful of random ones for the colour furthest
    /// from every mixer already there: two new mixers do not land on the same
    /// colour by chance.
    pub(crate) fn new_id(&self) -> MixViewId {
        const CANDIDATES: usize = 32;

        let ids = (0..CANDIDATES)
            .map(|_| crate::ui::random_u64())
            .collect::<Vec<_>>();

        self.pick_id(&ids).unwrap_or_else(|| {
            let mut next = MixId::new(crate::ui::random_u64());

            while next.is_empty() || self.views.contains_key(&next) {
                next = MixId::new(crate::ui::random_u64());
            }

            next
        })
    }

    /// The candidate whose colour is furthest from the colour of every view
    /// there is, or `None` if no candidate is free to take.
    fn pick_id(&self, candidates: &[u64]) -> Option<MixViewId> {
        let taken = self
            .views
            .iter()
            .map(|(id, config)| match config.color {
                api::Color::EMPTY => api::Style::seeded(id.get()).color,
                color => color,
            })
            .collect::<Vec<_>>();

        let distance = |a: api::Color, b: api::Color| {
            let d = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
            d(a.red(), b.red()) + d(a.green(), b.green()) + d(a.blue(), b.blue())
        };

        candidates
            .iter()
            .map(|&raw| MixId::new(raw))
            .filter(|id| !id.is_empty() && !self.views.contains_key(id))
            .max_by_key(|id| {
                let color = api::Style::seeded(id.get()).color;
                taken.iter().map(|&t| distance(color, t)).min()
            })
    }

    pub(crate) fn with(&self, id: MixViewId, config: MixConfig) -> Self {
        let mut next = self.clone();
        next.views.insert(id, config);
        next
    }

    /// The same set without one view. Any of them, including the first: no
    /// mixer is special, and the one that ships is unmade like any other.
    pub(crate) fn without(&self, id: MixViewId) -> Self {
        let mut next = self.clone();
        next.views.remove(&id);
        next
    }

    /// Read one view's settings back, or `None` if the payload is not a version
    /// this build understands.
    pub(crate) fn decode(value: &api::Value) -> Option<MixConfig> {
        let stored: api::StoredMix = value.decode()?;

        if stored.version != api::MIX_VERSION {
            tracing::warn!(
                version = stored.version,
                expected = api::MIX_VERSION,
                "Ignoring incompatible mixer view settings"
            );
            return None;
        }

        Some(MixConfig::from_stored(stored))
    }

    pub(crate) fn encode(&self, id: MixViewId) -> Option<api::Value> {
        api::value_of(&self.views.get(&id)?.to_stored())
    }

    /// The same set built from whatever rows arrived, and nothing else: no view
    /// is invented to stand in for a missing one, and no rows at all is the
    /// empty set. See the type's own note for why that is not a workspace with
    /// no mixers in it.
    pub(crate) fn from_rows(rows: impl IntoIterator<Item = (MixViewId, MixConfig)>) -> Self {
        Self {
            views: rows.into_iter().collect(),
        }
    }
}

/// The mixers' view state as everyone else sees it: every view's settings
/// (which includes what each is showing where its inputs go), which of them
/// are unlocked, what a drag is carrying, and the ways of changing any of
/// them.
#[derive(Clone, PartialEq)]
pub(crate) struct MixView {
    configs: Rc<MixConfigs>,
    session: SessionId,
    editing: Rc<BTreeSet<MixViewId>>,
    drag: Option<Drag>,
    set_configs: Callback<MixConfigs>,
    set_editing: Callback<(MixViewId, bool)>,
    set_drag: Callback<Option<Drag>>,
}

impl MixView {
    pub(crate) fn new(
        configs: Rc<MixConfigs>,
        session: SessionId,
        editing: Rc<BTreeSet<MixViewId>>,
        drag: Option<Drag>,
        set_configs: Callback<MixConfigs>,
        set_editing: Callback<(MixViewId, bool)>,
        set_drag: Callback<Option<Drag>>,
    ) -> Self {
        Self {
            configs,
            session,
            editing,
            drag,
            set_configs,
            set_editing,
            set_drag,
        }
    }

    /// Nothing stored, nothing wired - what a component with no provider above
    /// it gets instead of panicking. See `crate::ctx`.
    pub(crate) fn detached() -> Self {
        Self::new(
            Rc::new(MixConfigs::default()),
            SessionId::default(),
            Rc::new(BTreeSet::new()),
            None,
            Callback::noop(),
            Callback::noop(),
            Callback::noop(),
        )
    }

    /// Which session this is the mixers of, so a window that outlives a join
    /// can tell a session actually changed under it from a row of its own
    /// merely coming or going within the one it is still on.
    #[inline]
    pub(crate) fn session(&self) -> SessionId {
        self.session
    }

    /// One view's settings.
    #[inline]
    pub(crate) fn config(&self, id: MixViewId) -> MixConfig {
        self.configs.get(id)
    }

    /// What one view is called, which is simply "the mixer" until it is named.
    pub(crate) fn name_of(&self, id: MixViewId, l10n: &Phrases) -> AttrValue {
        let config = self.configs.get(id);

        if !config.name.is_empty() {
            return AttrValue::from(config.name);
        }

        l10n.text("mix-untitled").into()
    }

    /// **What tells two unnamed mixers apart**, which is the whole reason a
    /// mixer has a colour: [`Self::name_of`] answers *Mixer* for every one of
    /// them, so a menu offering three of them offered the same row three times.
    pub(crate) fn color_of(&self, id: MixViewId) -> api::Color {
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
    pub(crate) fn chosen_color(&self, id: MixViewId) -> api::Color {
        self.configs.get(id).color
    }

    pub(crate) fn set_color(&self, id: MixViewId, color: api::Color) {
        self.set_config(id, self.configs.get(id).with_color(color));
    }

    /// **Write this mixer's row if it has none**, so that every mixer on screen
    /// is one the windows menu can offer and one `WindowManager::prune` can tell
    /// from a mixer that was unmade.
    pub(crate) fn ensure(&self, id: MixViewId) {
        if self.exists(id) {
            return;
        }

        self.set_configs
            .emit(self.configs.with(id, self.configs.get(id)));
    }

    /// Whether there is a mixer by this name at all.
    pub(crate) fn exists(&self, id: MixViewId) -> bool {
        self.configs.ids().contains(&id)
    }

    /// Every mixer the windows menu offers, which is every mixer *somebody
    /// made*.
    pub(crate) fn listed(&self) -> Vec<MixViewId> {
        self.configs
            .ids()
            .into_iter()
            .filter(|&id| self.configs.get(id).feeding.is_none())
            .collect()
    }

    /// One view's arrangement as it is stored, which is what is handed to
    /// another session.
    #[inline]
    pub(crate) fn encode(&self, id: MixViewId) -> Option<api::Value> {
        self.configs.encode(id)
    }

    /// Whether one view may be rearranged: strips added, removed, hidden and
    /// dragged into place.
    #[inline]
    pub(crate) fn editing(&self, id: MixViewId) -> bool {
        self.editing.contains(&id)
    }

    #[inline]
    pub(crate) fn set_config(&self, id: MixViewId, config: MixConfig) {
        if self.configs.get(id) != config {
            self.set_configs.emit(self.configs.with(id, config));
        }
    }

    /// Show or hide one strip in one view. The same edit as writing the config
    /// back, said where it is made: it is the only one a *strip* makes about the
    /// view it is drawn in.
    #[inline]
    pub(crate) fn set_shown(&self, id: MixViewId, strip: StripKey, shown: bool) {
        self.set_config(id, self.configs.get(id).with_shown(strip, shown));
    }

    /// What one mixer's inputs section is showing in place of its inputs.
    #[inline]
    pub(crate) fn feeding(&self, id: MixViewId) -> Option<Feeding> {
        self.configs.get(id).feeding
    }

    /// Give one view's inputs section back, so it shows its own strips again.
    #[inline]
    pub(crate) fn clear_feeding(&self, id: MixViewId) {
        self.set_config(id, self.configs.get(id).without_feeding());
    }

    /// Turn one run of strips to a page, in one view.
    #[inline]
    pub(crate) fn set_page(&self, id: MixViewId, group: Group, page: usize) {
        self.set_config(id, self.configs.get(id).with_page(group, page));
    }

    /// The strip a drag has picked up, if any.
    #[inline]
    pub(crate) fn dragging(&self) -> Option<StripKey> {
        Some(self.drag?.source)
    }

    /// Where a drag in progress would land, if anywhere.
    #[inline]
    pub(crate) fn landing(&self) -> Option<Landing> {
        self.drag?.landing
    }

    /// Pick a strip up by its name.
    #[inline]
    pub(crate) fn take_up(&self, source: StripKey) {
        self.set_drag.emit(Some(Drag {
            source,
            landing: None,
        }));
    }

    /// Offer a place to a drag in progress.
    pub(crate) fn drag_over(&self, landing: Landing) {
        let Some(drag) = self.drag else {
            return;
        };

        let landing = landing.accepts(drag.source).then_some(landing);

        if drag.landing != landing {
            self.set_drag.emit(Some(Drag { landing, ..drag }));
        }
    }

    /// Take the aim off one place, if that is still where it points.
    pub(crate) fn drag_leave(&self, landing: Landing) {
        let Some(drag) = self.drag else {
            return;
        };

        if drag.landing == Some(landing) {
            self.set_drag.emit(Some(Drag {
                landing: None,
                ..drag
            }));
        }
    }

    /// Let go, dropped or abandoned. Called from `dragend`, which fires either
    /// way: a drag released over nothing still has to put the strips back.
    #[inline]
    pub(crate) fn put_down(&self) {
        if self.drag.is_some() {
            self.set_drag.emit(None);
        }
    }

    /// Let go over one place, answering the strip that was carried there.
    pub(crate) fn drop_on(&self, landing: Landing) -> Option<StripKey> {
        let drag = self.drag?;
        self.set_drag.emit(None);
        landing.accepts(drag.source).then_some(drag.source)
    }

    /// Add a mixer, with everything on show, and answer which one it is so the
    /// caller can open its window.
    pub(crate) fn add_view(&self) -> MixViewId {
        let id = self.configs.new_id();
        self.set_configs
            .emit(self.configs.with(id, MixConfig::default()));
        id
    }

    /// Forget a mixer's arrangement. The window is closed by whoever owns the
    /// layout; this is only the settings going with it.
    pub(crate) fn remove_view(&self, id: MixViewId) {
        self.set_configs.emit(self.configs.without(id));
        self.set_editing(id, false);
    }

    #[inline]
    pub(crate) fn set_editing(&self, id: MixViewId, editing: bool) {
        if self.editing(id) != editing {
            self.set_editing.emit((id, editing));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use api::{Direction, MixId, PortId, ValueExt};

    use super::{FIRST_VIEW, Flow, Group, MixConfig, MixConfigs, PAGE_ALL, StripKey};

    /// **A strip is spelled the same way here as in an address**, which
    /// [`StripKey::to_token`] says it is and nothing checked.
    #[test]
    fn a_strip_token_is_spelled_as_an_address_spells_it() {
        use api::{ControlAddress, ControlStrip, StripControl};

        let cases = [
            (
                StripKey::Port(Direction::Input, PortId::new(7)),
                ControlStrip::Port {
                    direction: Direction::Input,
                    port: PortId::new(7),
                },
            ),
            (
                StripKey::Port(Direction::Output, PortId::new(7)),
                ControlStrip::Port {
                    direction: Direction::Output,
                    port: PortId::new(7),
                },
            ),
            (
                StripKey::Bus(api::BusId::new(3)),
                ControlStrip::Bus {
                    bus: api::BusId::new(3),
                },
            ),
            (
                StripKey::Dca(api::DcaId::new(4)),
                ControlStrip::Dca {
                    dca: api::DcaId::new(4),
                },
            ),
        ];

        for (key, strip) in cases {
            let address = ControlAddress::Strip {
                strip,
                control: StripControl::Gain,
            }
            .to_string();

            let word = address.split(':').next().expect("a kind");

            assert!(
                key.to_token().starts_with(&format!("{word}:")),
                "{} is spelled {} where an address spells it {word}:",
                key.to_token(),
                key.to_token()
            );

            assert_eq!(StripKey::from_token(&key.to_token()), Some(key));
        }
    }

    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what livemix left behind and what this has to go on
    /// reading — a value built in Rust would only ever test this build against
    /// itself.
    fn stored(json: &str) -> api::Value {
        api::value_from_json(json).expect("a payload is JSON")
    }

    /// One view's row as the JSON it is stored as, which is what the assertions
    /// about spelling are about.
    fn json(configs: &MixConfigs, id: MixId) -> String {
        configs
            .encode(id)
            .and_then(|value| value.to_json())
            .expect("a stored view")
    }

    #[test]
    fn everything_is_one_page_until_a_size_is_chosen() {
        let config = MixConfig::default();

        assert_eq!(config.page_size, PAGE_ALL);
        assert_eq!(config.pages(0), 1, "an empty group still has its add slot");
        assert_eq!(config.pages(50), 1);
        assert_eq!(config.page_range(0, 50), (0, 50));
    }

    #[test]
    fn a_page_holds_its_size_and_the_last_one_holds_the_rest() {
        let config = MixConfig {
            page_size: 4,
            ..MixConfig::default()
        };

        assert_eq!(config.pages(9), 3);
        assert_eq!(config.page_range(0, 9), (0, 4));
        assert_eq!(config.page_range(2, 9), (8, 9));

        assert_eq!(config.page_range(9, 9), (9, 9));
    }

    #[test]
    fn a_page_is_named_after_the_strips_on_it() {
        let config = MixConfig {
            page_size: 4,
            ..MixConfig::default()
        };

        assert_eq!(config.page_label(0, 10), Some((1, 4)));
        assert_eq!(config.page_label(1, 10), Some((5, 8)));

        assert_eq!(config.page_label(2, 10), Some((9, 10)));

        assert_eq!(config.page_label(2, 9), Some((9, 9)));

        assert_eq!(config.page_label(9, 9), None);
        assert_eq!(config.page_label(0, 0), None);

        let all = MixConfig::default();
        assert_eq!(all.page_label(0, 12), Some((1, 12)));
        assert_eq!(all.page_label(0, 0), None);
    }

    #[test]
    fn views_survive_the_round_trip() {
        let hidden = BTreeSet::from([
            StripKey::Port(Direction::Input, PortId::new(7)),
            StripKey::Bus(api::BusId::new(3)),
        ]);

        let configs = MixConfigs::default()
            .with(
                FIRST_VIEW,
                MixConfig {
                    name: "Tracking".to_owned(),
                    show_inputs: false,
                    page_size: 8,
                    hidden: hidden.clone(),
                    ..MixConfig::default()
                },
            )
            .with(
                MixId::new(4),
                MixConfig {
                    name: "Broadcast".to_owned(),
                    ..MixConfig::default()
                },
            );

        let read = MixConfigs::from_rows(configs.ids().into_iter().map(|id| {
            let payload = configs.encode(id).expect("a stored view");
            (id, MixConfigs::decode(&payload).expect("decodes"))
        }));

        assert_eq!(read, configs);
        assert_eq!(read.get(FIRST_VIEW).hidden, hidden);
        assert!(
            read.get(FIRST_VIEW)
                .shows(StripKey::Port(Direction::Input, PortId::new(9)))
        );
        assert!(read.get(MixId::new(4)).hidden.is_empty());
        assert_eq!(read.ids(), vec![FIRST_VIEW, MixId::new(4)]);
        assert_eq!(MixConfigs::decode(&stored("{\"version\":999}")), None);
        assert!(
            configs.encode(MixId::new(9)).is_none(),
            "a view that is not stored"
        );
    }

    /// The configuration strip is shown unless a view hides it, and hiding it
    /// is remembered by that view alone.
    #[test]
    fn a_hidden_configuration_strip_is_remembered_per_view() {
        let configs = MixConfigs::default()
            .with(
                FIRST_VIEW,
                MixConfig {
                    show_config: false,
                    ..MixConfig::default()
                },
            )
            .with(MixId::new(4), MixConfig::default());

        assert!(json(&configs, FIRST_VIEW).contains("\"show-config\":false"));
        assert!(!json(&configs, MixId::new(4)).contains("show-config"));

        let read = |id| MixConfigs::decode(&configs.encode(id).unwrap()).unwrap();
        assert!(!read(FIRST_VIEW).show_config);
        assert!(read(MixId::new(4)).show_config);
    }

    /// **A view stored while the bar could be hidden still reads.** The control
    /// that wrote `bar-hidden` is gone and so is the field behind it, but the
    /// rows livemix already wrote still carry the key: a session that has one
    /// has to come back as the mixer it was set to rather than as a default
    /// one, which is what dropping a stored field quietly risks.
    #[test]
    fn a_view_stored_with_the_bar_setting_still_reads() {
        let payload = stored(&format!(
            "{{\"version\":{},\"name\":\"Tracking\",\"page-size\":8,\"bar-hidden\":true}}",
            api::MIX_VERSION,
        ));

        let config = MixConfigs::decode(&payload).expect("a view that still names the old setting");

        assert_eq!(config.name, "Tracking");
        assert_eq!(config.page_size, 8);
        assert_eq!(
            config,
            MixConfig {
                name: "Tracking".to_owned(),
                page_size: 8,
                ..MixConfig::default()
            }
        );
    }

    /// Every key is kebab-case, which is the one thing about the payload that
    /// cannot be seen from the types: `musli` spells these, and a field added
    /// without the rename on the container goes out in Rust's spelling and is
    /// read back by nothing.
    #[test]
    fn a_stored_view_spells_its_keys_in_kebab_case() {
        let configs = MixConfigs::default().with(
            FIRST_VIEW,
            MixConfig {
                show_inputs: false,
                show_outputs: false,
                show_buses: false,
                show_dcas: false,
                show_config: false,
                page_size: 8,
                feeding: Some(super::Feeding::Routes(
                    StripKey::Bus(api::BusId::new(3)),
                    Flow::Receives,
                )),
                ..MixConfig::default()
            },
        );

        let payload = json(&configs, FIRST_VIEW);

        for key in [
            "show-inputs",
            "show-outputs",
            "show-buses",
            "show-dcas",
            "show-config",
            "page-size",
        ] {
            assert!(payload.contains(&format!("\"{key}\"")), "missing {key}");
        }

        assert!(
            !payload.contains('_'),
            "a key is still spelled with one: {payload}"
        );
    }

    /// What a mixer's inputs section has been given over to is part of what that
    /// view *shows*, so it is stored with the rest of it: a mixer that came
    /// back showing its inputs is a mixer that forgot what it was set to.
    #[test]
    fn send_to_fader_survives_the_round_trip() {
        for feeding in [
            super::Feeding::Dca(api::DcaId::new(9)),
            super::Feeding::Routes(StripKey::Bus(api::BusId::new(3)), Flow::Receives),
            super::Feeding::Routes(StripKey::Bus(api::BusId::new(3)), Flow::Sends),
            super::Feeding::Routes(
                StripKey::Port(Direction::Input, api::PortId::new(4)),
                Flow::Sends,
            ),
            super::Feeding::Routes(
                StripKey::Port(Direction::Output, api::PortId::new(5)),
                Flow::Receives,
            ),
        ] {
            let configs = MixConfigs::default().with(
                FIRST_VIEW,
                MixConfig {
                    feeding: Some(feeding),
                    ..MixConfig::default()
                },
            );

            let payload = configs.encode(FIRST_VIEW).expect("a stored view");
            let read = MixConfigs::decode(&payload).expect("decodes");

            assert_eq!(read.feeding, Some(feeding));
        }
    }

    /// Which page each run is turned to is part of what a view shows, so it is
    /// stored with the rest of it: a session is one arrangement looked at from
    /// however many screens are on it, and a page turned on one of them is not a
    /// fact about that browser.
    #[test]
    fn a_turned_page_survives_the_round_trip() {
        let group = Group::Ports(Direction::Input);

        let config = MixConfig::default().with_page(group, 2);
        assert_eq!(config.page(group), 2);
        assert_eq!(config.page(Group::Buses), 0, "a run nobody has turned");

        let configs = MixConfigs::default().with(FIRST_VIEW, config);
        let payload = configs.encode(FIRST_VIEW).expect("a stored view");
        let read = MixConfigs::decode(&payload).expect("decodes");

        assert_eq!(read.page(group), 2);

        let back = read.with_page(group, 0);
        assert!(back.pages.is_empty());

        let payload = json(&MixConfigs::default().with(FIRST_VIEW, back), FIRST_VIEW);

        assert!(
            !payload.contains("pages"),
            "the first page is written as a key of its own: {payload}"
        );
    }

    /// A page size is the one change that takes every run back to its first
    /// page: the strip that was in front of you is on a different page now, and
    /// there is no sensible page to be on if it is not that one. Hiding a group
    /// is not that: the strips have not moved, only the groups around them.
    #[test]
    fn a_page_size_starts_every_run_again_and_hiding_one_does_not() {
        let config = MixConfig::default()
            .with_page(Group::Ports(Direction::Input), 3)
            .with_page(Group::Buses, 1);

        assert!(config.with_page_size(8).pages.is_empty());
        assert_eq!(config.with_page_size(8).page_size, 8);

        let hidden = MixConfig {
            show_buses: false,
            ..config.clone()
        };

        assert_eq!(hidden.page(Group::Buses), 1);
    }

    /// A group this build has no name for is dropped, exactly as an unknown
    /// strip is: a run added later must not make an older build refuse the whole
    /// arrangement, and a run nothing has turned is simply on its first page.
    #[test]
    fn an_unknown_group_is_dropped_rather_than_refused() {
        let payload = r#"{"version":4,"pages":{"pi":2,"zz":9}}"#;
        let view = MixConfigs::decode(&stored(payload)).expect("decodes");

        assert_eq!(view.page(Group::Ports(Direction::Input)), 2);
        assert_eq!(view.pages.len(), 1);
    }

    /// No mixer is special. The first can be closed like any other, and a
    /// session left with none comes back with none; the toolbar is where
    /// another is opened from.
    #[test]
    fn every_view_can_be_removed_including_the_first() {
        let second = MixId::new(2);

        let configs = MixConfigs::default()
            .with(FIRST_VIEW, MixConfig::default())
            .with(second, MixConfig::default());

        assert_eq!(configs.without(FIRST_VIEW).ids(), vec![second]);
        assert_eq!(configs.without(second).ids(), vec![FIRST_VIEW]);
        assert!(configs.without(FIRST_VIEW).without(second).ids().is_empty());

        let read = MixConfigs::decode(&stored(r#"{"version":4}"#)).expect("decodes");
        assert_eq!(read, MixConfig::default());
    }

    /// A strip hidden in one view is untouched in every other: hiding is how one
    /// tab is narrowed, not a change to the mixer everyone shares.
    #[test]
    fn hiding_a_strip_is_a_property_of_one_view() {
        let strip = StripKey::Dca(api::DcaId::new(2));
        let hidden = MixConfig::default().with_shown(strip, false);

        assert!(!hidden.shows(strip));
        assert!(MixConfig::default().shows(strip));
        assert!(hidden.with_shown(strip, true).shows(strip));
    }

    #[test]
    fn only_hidden_exceptions_are_saved_and_showing_restores_the_default() {
        assert_eq!(MixConfigs::SCOPE, api::ConfigScope::Session);
        for strip in [
            StripKey::Port(Direction::Input, PortId::new(7)),
            StripKey::Port(Direction::Output, PortId::new(8)),
            StripKey::Bus(api::BusId::new(9)),
            StripKey::Dca(api::DcaId::new(10)),
        ] {
            let fresh = MixConfig::default();
            assert!(fresh.shows(strip));
            let hidden = fresh.with_shown(strip, false);
            let configs = MixConfigs::default().with(FIRST_VIEW, hidden);
            let payload = configs.encode(FIRST_VIEW).expect("view row");
            let written = payload.to_json().expect("JSON");
            assert!(written.contains("\"hidden\""));
            assert!(!written.contains("\"shown\""));
            let read = MixConfigs::decode(&payload).expect("current view");
            assert!(!read.shows(strip));

            let restored = read.with_shown(strip, true);
            assert_eq!(restored, fresh);
            let configs = configs.with(FIRST_VIEW, restored);
            assert!(!json(&configs, FIRST_VIEW).contains("\"hidden\""));
            let reloaded = MixConfigs::decode(&configs.encode(FIRST_VIEW).unwrap()).unwrap();
            assert!(reloaded.shows(strip));
        }
    }

    #[test]
    fn the_retired_mixer_view_envelope_is_not_loaded() {
        assert_eq!(MixConfigs::decode(&stored(r#"{"version":3}"#)), None);
        assert_eq!(
            MixConfigs::decode(&stored(r#"{"version":4}"#)),
            Some(MixConfig::default())
        );
    }

    /// Nothing is invented to fill a set out: not the first view, not a view
    /// whose row has not arrived. A mixer that was unmade is gone, and a set
    /// built without it must not put it back on the next join.
    #[test]
    fn nothing_is_invented_to_stand_in_for_a_view_that_is_not_stored() {
        assert!(MixConfigs::default().ids().is_empty());
        assert!(MixConfigs::from_rows([]).ids().is_empty());

        assert_eq!(MixConfigs::default().get(FIRST_VIEW), MixConfig::default());
    }

    /// **A colour nobody chose is not written down**, and is not
    /// [`api::Color::EMPTY`] on screen either: that is the never-chosen
    /// sentinel, and what it means for a mixer is the colour its identifier
    /// gives it. Same rule, same wording, as a surface's — the two runs stand in
    /// one menu, so they share [`api::Style::seeded`] and must not drift apart.
    #[test]
    fn a_colour_nobody_chose_is_not_written_down() {
        let configs = MixConfigs::default().with(FIRST_VIEW, MixConfig::default());
        let payload = json(&configs, FIRST_VIEW);

        assert!(
            !payload.contains("color"),
            "a colour nobody chose was written down: {payload}"
        );

        assert_ne!(
            api::Style::seeded(FIRST_VIEW.get()).color,
            api::Color::EMPTY
        );

        assert_ne!(
            api::Style::seeded(FIRST_VIEW.get()).color,
            api::Style::seeded(MixId::new(0x20).get()).color
        );
    }

    /// **A new mixer does not take a colour another one already has.**
    #[test]
    fn a_new_mixer_takes_a_colour_nobody_has() {
        let mut configs = MixConfigs::default();

        for raw in 1..=6u64 {
            let taken = configs
                .views
                .keys()
                .map(|id| api::Style::seeded(id.get()).color)
                .collect::<Vec<_>>();

            let candidates = (1..=64u64).map(|n| n * 0x1_0001).collect::<Vec<_>>();
            let id = configs.pick_id(&candidates).expect("a free candidate");

            assert!(
                !taken.contains(&api::Style::seeded(id.get()).color),
                "mixer {raw} took a colour that was in use"
            );

            configs = configs.with(id, MixConfig::default());
        }
    }

    /// With nothing free the pick is still an id, and a taken one is never it.
    #[test]
    fn a_taken_id_is_never_picked() {
        let configs = MixConfigs::default().with(MixId::new(7), MixConfig::default());

        assert_eq!(configs.pick_id(&[7]), None);
        assert_eq!(configs.pick_id(&[0, 7, 9]), Some(MixId::new(9)));
    }

    /// A colour somebody *did* choose survives the round trip.
    #[test]
    fn a_chosen_colour_is_stored_and_read_back() {
        let chosen = api::Color::new(0x12, 0x34, 0x56, 0xff);
        let configs =
            MixConfigs::default().with(FIRST_VIEW, MixConfig::default().with_color(chosen));

        let payload = configs.encode(FIRST_VIEW).expect("a stored view");
        let read = MixConfigs::decode(&payload).expect("decodes");

        assert_eq!(read.color, chosen);
    }

    /// **A mixer given over to a strip's routes is not one the menu offers.**
    #[test]
    fn a_routes_panel_is_not_offered_as_a_mixer() {
        let routes = MixId::new(0x20);

        let configs = MixConfigs::default()
            .with(FIRST_VIEW, MixConfig::default())
            .with(
                routes,
                MixConfig::default().with_feeding(super::Feeding::Routes(
                    StripKey::Bus(api::BusId::new(1)),
                    Flow::Receives,
                )),
            );

        assert_eq!(configs.ids(), vec![FIRST_VIEW, routes]);

        let listed = configs
            .ids()
            .into_iter()
            .filter(|&id| configs.get(id).feeding.is_none())
            .collect::<Vec<_>>();

        assert_eq!(listed, vec![FIRST_VIEW]);
    }
}
