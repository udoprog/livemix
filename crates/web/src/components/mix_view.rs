//! What the mixers are showing, and which of them may be rearranged.
//!
//! None of this belongs to the model: it is how one browser is looking at the
//! model right now. It lives above the surface all the same, because it is
//! persisted like a setting, so the surface comes back the way it was left, and
//! because the mixer is not the only thing that has ever needed to read it.
//!
//! There is more than one mixer. Each is a *view* — a name, which groups of
//! strips it shows, and which individual strips it hides — so a session can
//! carry a tab for tracking and a tab for the broadcast feed, each holding
//! exactly the strips that job needs. They are all stored under the one `mix`
//! key rather than a key each, because they are read and written together: a
//! session restores every tab it had or none of them.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{BusId, DcaId, Direction, PortId};
use serde::{Deserialize, Serialize};
use yew::prelude::*;

use crate::ui::{GraphFilter, WindowId};

use crate::l10n::{L10n, args};

/// Stored under the database's `mix` config key.
///
/// Version 2 is the move from one mixer to several. A version 1 payload
/// described a single surface, which is exactly what one view is, so it is read
/// as the default view rather than discarded — the arrangement someone had is
/// the arrangement they get back, now as the first tab.
const MIX_VERSION: u32 = 2;

/// The page sizes offered, in the order they are offered. [`PAGE_ALL`] first,
/// because a surface small enough not to need paging is the normal case.
pub(crate) const PAGE_SIZES: &[usize] = &[PAGE_ALL, 4, 8, 12, 16, 24];

/// A page size meaning "however many there are".
pub(crate) const PAGE_ALL: usize = 0;

/// Which mixer a window is showing. Part of the window's identity, so two
/// mixers are two windows and the layout remembers each.
pub(crate) type MixViewId = u32;

/// The id the first mixer gets, and the one a stored window falls back to when
/// its number will not parse.
///
/// It is not special in any other way. Every mixer can be closed, including this
/// one — the status bar is where another is opened from, so there is always a
/// way back even from an empty workspace, and a first mixer that could not be
/// closed was a tab you had to keep whether or not it was the one you wanted.
pub(crate) const FIRST_VIEW: MixViewId = 1;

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
    ///
    /// One answer rather than one per surface, for the same reason
    /// [`WindowId::icon`] is one: a run of strips and the window that shows the
    /// same thing wearing different pictures is two names for one idea.
    ///
    /// A port's is asked of the links window rather than repeated here, so that
    /// what the mixer calls its inputs and what the patchbay calls the same side
    /// of the graph cannot drift apart.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Group::Ports(direction) => WindowId::Graph(GraphFilter::side(direction)).icon(),
            // Sources summed into one signal, which is the whole of what a bus
            // is.
            Group::Buses => "square-3-stack-3d",
            // A set of strips ridden together. Not a fader: a DCA carries no
            // signal, only the strips under it.
            Group::Dcas => "rectangle-group",
        }
    }
}

/// One strip, named in a way that survives being written to the database and
/// read back by another browser.
///
/// This is the one name a strip has on the surface: what a view stores to hide
/// it, what a drag carries, and what a run is paged by. They were two identical
/// enums for a while, one per job, which meant every strip on the surface built
/// itself both of them from the same two fields.
///
/// The raw `u64` rather than the base64 an id prints as: this is a storage
/// format, and one that reads back as a number is one that can be checked by
/// eye against the tables the strips came from.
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

    fn to_token(self) -> String {
        match self {
            StripKey::Port(Direction::Input, id) => format!("pi:{}", id.get()),
            StripKey::Port(Direction::Output, id) => format!("po:{}", id.get()),
            StripKey::Bus(id) => format!("b:{}", id.get()),
            StripKey::Dca(id) => format!("d:{}", id.get()),
        }
    }

    /// A token this build does not recognize answers `None` and is dropped:
    /// a strip kind added later must not make an older build refuse the whole
    /// arrangement, and a strip nothing hides is simply shown.
    fn from_token(token: &str) -> Option<Self> {
        let (kind, raw) = token.split_once(':')?;
        let raw = raw.parse::<u64>().ok()?;

        Some(match kind {
            "pi" => StripKey::Port(Direction::Input, PortId::new(raw)),
            "po" => StripKey::Port(Direction::Output, PortId::new(raw)),
            "b" => StripKey::Bus(BusId::new(raw)),
            "d" => StripKey::Dca(DcaId::new(raw)),
            _ => return None,
        })
    }
}

fn shown() -> bool {
    true
}

/// JSON envelope for one view.
#[derive(Debug, Serialize, Deserialize)]
struct StoredView {
    #[serde(default)]
    name: String,
    #[serde(default = "shown")]
    show_inputs: bool,
    #[serde(default = "shown")]
    show_outputs: bool,
    #[serde(default = "shown")]
    show_buses: bool,
    #[serde(default = "shown")]
    show_dcas: bool,
    #[serde(default)]
    page_size: usize,
    #[serde(default)]
    hidden: Vec<String>,
}

/// JSON envelope for the whole set.
///
/// The version 1 fields sit alongside `views` so that one payload can be read
/// either way: a stored version 1 is a single view and is read out of the flat
/// fields, and anything written since is read out of `views`.
#[derive(Debug, Serialize, Deserialize)]
struct StoredMix {
    version: u32,
    #[serde(default)]
    views: BTreeMap<MixViewId, StoredView>,
    #[serde(flatten)]
    legacy: StoredView,
}

/// Which groups of strips one mixer is showing, which of them it hides, and how
/// many of each at a time.
///
/// Every group is independent, so a view can be narrowed to exactly the strips
/// being worked on rather than to one preset arrangement of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MixConfig {
    /// What the tab is called. Empty means it has never been named, and the
    /// surface falls back to numbering it.
    pub(crate) name: String,
    pub(crate) show_inputs: bool,
    pub(crate) show_outputs: bool,
    pub(crate) show_buses: bool,
    pub(crate) show_dcas: bool,
    /// How many strips one group shows at a time, or [`PAGE_ALL`] for all of
    /// them.
    pub(crate) page_size: usize,
    /// The strips this view does not show.
    ///
    /// Hidden rather than removed: the strip is still on the mixer everyone
    /// shares, and every other view still shows it. While the surface is
    /// unlocked they are all drawn anyway, marked, because a strip you cannot
    /// see is one you cannot un-hide.
    pub(crate) hidden: BTreeSet<StripKey>,
}

impl Default for MixConfig {
    #[inline]
    fn default() -> Self {
        Self {
            name: String::new(),
            // The ports on either side and the strip of every bus: the whole
            // signal path at a glance, without the routes inside each bus.
            show_inputs: true,
            show_outputs: true,
            show_buses: true,
            show_dcas: true,
            page_size: PAGE_ALL,
            hidden: BTreeSet::new(),
        }
    }
}

impl MixConfig {
    /// Whether this view draws `strip` at all when the surface is locked.
    #[inline]
    pub(crate) fn shows(&self, strip: StripKey) -> bool {
        !self.hidden.contains(&strip)
    }

    /// The same view with one strip hidden, or shown again.
    pub(crate) fn with_shown(&self, strip: StripKey, shown: bool) -> Self {
        let mut next = self.clone();

        if shown {
            next.hidden.remove(&strip);
        } else {
            next.hidden.insert(strip);
        }

        next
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

    /// The strips one page holds, as they are numbered on the surface: 1-based,
    /// and the end is what the page actually holds rather than what it has room
    /// for — a page is named after the strips on it, and a last page reading
    /// `9-12` when there are ten of them names two that are not there.
    ///
    /// `None` for a page past the end, which holds nothing to name.
    pub(crate) fn page_label(&self, page: usize, total: usize) -> Option<(usize, usize)> {
        let (start, end) = self.page_range(page, total);

        if start == end {
            return None;
        }

        Some((start + 1, end))
    }

    fn to_stored(&self) -> StoredView {
        StoredView {
            name: self.name.clone(),
            show_inputs: self.show_inputs,
            show_outputs: self.show_outputs,
            show_buses: self.show_buses,
            show_dcas: self.show_dcas,
            page_size: self.page_size,
            hidden: self.hidden.iter().map(|k| k.to_token()).collect(),
        }
    }

    fn from_stored(stored: StoredView) -> Self {
        Self {
            name: stored.name,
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
        }
    }
}

/// Every mixer view this session has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MixConfigs {
    views: BTreeMap<MixViewId, MixConfig>,
}

impl Default for MixConfigs {
    #[inline]
    fn default() -> Self {
        Self {
            views: BTreeMap::from([(FIRST_VIEW, MixConfig::default())]),
        }
    }
}

impl MixConfigs {
    /// The configuration key these settings are stored under.
    pub(crate) const KEY: &'static str = "mix";

    /// Which strips are on show is the whole of what a session is for, so it is
    /// stored per session rather than once for the machine: two people on the
    /// same mixer are expected to be looking at different parts of it.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Session;

    /// One view's settings, or the defaults for a view that is not stored —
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

    /// The id a new view would take: one past the highest, so an id is never
    /// reused by a view that is not the one the layout remembers.
    pub(crate) fn next_id(&self) -> MixViewId {
        self.views
            .keys()
            .copied()
            .max()
            .map_or(FIRST_VIEW, |id| id.saturating_add(1))
    }

    pub(crate) fn with(&self, id: MixViewId, config: MixConfig) -> Self {
        let mut next = self.clone();
        next.views.insert(id, config);
        next
    }

    /// The same set without one view. Any of them, including the first: the
    /// arrangement goes with the window that held it.
    pub(crate) fn without(&self, id: MixViewId) -> Self {
        let mut next = self.clone();
        next.views.remove(&id);
        next
    }

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub(crate) fn decode(payload: &str) -> Option<Self> {
        let stored: StoredMix = serde_json::from_str(payload).ok()?;

        // A single surface is one view, so an arrangement made before there
        // were tabs comes back as the tab it always was.
        if stored.version == 1 {
            return Some(Self {
                views: BTreeMap::from([(FIRST_VIEW, MixConfig::from_stored(stored.legacy))]),
            });
        }

        if stored.version != MIX_VERSION {
            return None;
        }

        let views = stored
            .views
            .into_iter()
            .map(|(id, view)| (id, MixConfig::from_stored(view)))
            .collect::<BTreeMap<_, _>>();

        // No view is inserted to stand in for a missing one: a session that was
        // left with every mixer closed comes back with every mixer closed.
        Some(Self { views })
    }

    pub(crate) fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&StoredMix {
            version: MIX_VERSION,
            views: self
                .views
                .iter()
                .map(|(&id, view)| (id, view.to_stored()))
                .collect(),
            legacy: MixConfig::default().to_stored(),
        })
    }
}

/// The mixers' view state as everyone else sees it: every view's settings,
/// which of them are unlocked, and the ways of changing either.
#[derive(Clone, PartialEq)]
pub(crate) struct MixView {
    configs: Rc<MixConfigs>,
    /// The views that are unlocked, by id. A set rather than one flag, because
    /// the lock belongs to the mixer whose pencil was pressed: what it guards is
    /// that mixer's own arrangement, and two mixers can be on screen at once —
    /// one unlocked to be rearranged beside another being mixed on.
    editing: Rc<BTreeSet<MixViewId>>,
    set_configs: Callback<MixConfigs>,
    set_editing: Callback<(MixViewId, bool)>,
}

impl MixView {
    pub(crate) fn new(
        configs: Rc<MixConfigs>,
        editing: Rc<BTreeSet<MixViewId>>,
        set_configs: Callback<MixConfigs>,
        set_editing: Callback<(MixViewId, bool)>,
    ) -> Self {
        Self {
            configs,
            editing,
            set_configs,
            set_editing,
        }
    }

    /// One view's settings.
    #[inline]
    pub(crate) fn config(&self, id: MixViewId) -> MixConfig {
        self.configs.get(id)
    }

    /// What one view is called, falling back to its place in the set when it
    /// has never been named.
    ///
    /// The number is only worth saying once there is something to tell it
    /// apart from: a lone surface titled "Mixer 1" reads as one of several and
    /// sends you looking for the rest, so it is simply the mixer.
    pub(crate) fn name_of(&self, id: MixViewId, l10n: &L10n) -> String {
        let config = self.configs.get(id);

        if !config.name.is_empty() {
            return config.name;
        }

        let ids = self.configs.ids();

        if ids.len() <= 1 {
            return l10n.text("mix-untitled");
        }

        let position = ids
            .iter()
            .position(|&other| other == id)
            .map_or(id as usize, |index| index + 1);

        l10n.msg("mix-untitled-numbered", &args([("position", position)]))
    }

    /// Whether one view may be rearranged: strips added, removed, hidden and
    /// dragged into place.
    ///
    /// Off by default, because every one of those actions is a mistake waiting
    /// to happen on a surface that is otherwise only ever mixed on. Asked per
    /// view for the same reason it is off by default: a mixer nobody unlocked is
    /// a mixer nobody can disarrange, and one pencil unlocking every tab is the
    /// mistake waiting to happen on all the ones that were not being looked at.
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

    /// Add a mixer, with everything on show, and answer which one it is so the
    /// caller can open its window.
    pub(crate) fn add_view(&self) -> MixViewId {
        let id = self.configs.next_id();
        self.set_configs
            .emit(self.configs.with(id, MixConfig::default()));
        id
    }

    /// Forget a mixer's arrangement. The window is closed by whoever owns the
    /// layout; this is only the settings going with it.
    ///
    /// Its lock goes the same way. An id is never handed out twice, so a left
    /// behind one could not be inherited by the next mixer opened — but the set
    /// is what says which mixers are unlocked, and one naming a mixer that is
    /// not there is a statement about nothing.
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

    use api::{Direction, PortId};

    use super::{FIRST_VIEW, MixConfig, MixConfigs, PAGE_ALL, StripKey};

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

        // A page past the end shows nothing rather than reaching past it, which
        // is what a group that has just lost its last strips leaves behind.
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

        // Two of them, so the button says so rather than naming the two slots
        // beside them that hold nothing.
        assert_eq!(config.page_label(2, 10), Some((9, 10)));

        // One strip left over reads as one number, which the button draws on a
        // single line.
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
                4,
                MixConfig {
                    name: "Broadcast".to_owned(),
                    ..MixConfig::default()
                },
            );

        let payload = configs.encode().expect("encodes");
        let read = MixConfigs::decode(&payload).expect("decodes");

        assert_eq!(read, configs);
        assert_eq!(read.get(FIRST_VIEW).hidden, hidden);
        assert_eq!(read.ids(), vec![FIRST_VIEW, 4]);
        assert_eq!(MixConfigs::decode("{\"version\":999}"), None);
    }

    /// An arrangement made when there was one mixer is that mixer, so it comes
    /// back as the first tab rather than being thrown away for a default.
    #[test]
    fn a_single_surface_is_read_as_the_default_view() {
        let payload = r#"{"version":1,"show_inputs":false,"show_buses":true,"page_size":4}"#;
        let read = MixConfigs::decode(payload).expect("decodes");

        assert_eq!(read.ids(), vec![FIRST_VIEW]);
        assert_eq!(
            read.get(FIRST_VIEW),
            MixConfig {
                show_inputs: false,
                show_outputs: true,
                show_buses: true,
                show_dcas: true,
                page_size: 4,
                ..MixConfig::default()
            }
        );
    }

    /// No mixer is special. The first can be closed like any other, and a
    /// session left with none comes back with none — the status bar is where
    /// another is opened from.
    #[test]
    fn every_view_can_be_removed_including_the_first() {
        let configs = MixConfigs::default().with(2, MixConfig::default());

        assert_eq!(configs.without(FIRST_VIEW).ids(), vec![2]);
        assert_eq!(configs.without(2).ids(), vec![FIRST_VIEW]);
        assert!(configs.without(FIRST_VIEW).without(2).ids().is_empty());

        let payload = r#"{"version":2,"views":{"5":{}}}"#;
        let read = MixConfigs::decode(payload).expect("decodes");
        assert_eq!(read.ids(), vec![5]);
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

    /// An id is never handed out twice, so a closed tab's layout entry cannot be
    /// inherited by the next one opened.
    #[test]
    fn a_new_view_takes_an_id_no_view_has_had() {
        let configs = MixConfigs::default().with(9, MixConfig::default());
        assert_eq!(configs.next_id(), 10);
        assert_eq!(configs.without(9).next_id(), 2);
    }
}
