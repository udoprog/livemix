//! What the mixers are showing, and which of them may be rearranged.
//!
//! None of this belongs to the model: it is how one browser is looking at the
//! model right now. It lives above the surface all the same, because it is
//! persisted like a setting, so the surface comes back the way it was left, and
//! because the mixer is not the only thing that has ever needed to read it.
//!
//! There is more than one mixer. Each is a *view* (a name, a colour, which
//! groups of strips it shows, and which individual strips it hides), so a
//! session can carry a tab for tracking and a tab for the broadcast feed, each
//! holding exactly the strips that job needs. Each is stored under `mix[<id>]`,
//! keyed by an identifier of its own, so hiding a strip in one mixer writes
//! that mixer and nothing else.
//!
//! **A mixer outlives the window it is drawn in**, exactly as a surface does:
//! it is arranged rather than configured, and closing the box it was drawn in
//! is not a decision to throw the arrangement away. The windows menu is where a
//! closed one is opened again and where one is unmade for good. The single
//! exception is a view given over to a strip's routes ([`Feeding`]), which is a
//! panel a press put up rather than a mixer somebody made and still goes with
//! its window; see [`MixView::listed`].

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{BusId, DcaId, Direction, MixId, PortId, ValueExt};
use musli::{Decode, Encode};
use yew::prelude::*;

use crate::Global;
use crate::components::{Flow, auto_color};
use crate::ui::{GraphFilter, WindowKind};

use crate::l10n::L10n;
use crate::stored::is_default;

/// Stored under the database's `mix` config key.
///
/// Version 2 was the move from one mixer to several; version 3 is every key in
/// the payload becoming kebab-case, which renames every multi-word field and
/// takes the version 1 shape with it: a single flat view read out of the same
/// names. Neither can be read now, and read as-is either would come back as a
/// mixer showing everything, claiming to be the arrangement that was stored.
///
/// `pages` was added without a bump, which is the same reading `solo` was
/// renamed under: it is a *new* optional key rather than a renamed one, so a
/// payload from before it has every group at its first page, which is where a
/// group nobody has turned stands anyway. Nothing else in the payload is read
/// differently, so there is nothing here that would come back claiming to be
/// what was stored while being the shipped arrangement, and bumping would throw
/// away every session's mixers to add a setting that defaults to what they were
/// already doing.
const MIX_VERSION: u32 = 3;

/// The page sizes offered, in the order they are offered. [`PAGE_ALL`] first,
/// because a surface small enough not to need paging is the normal case.
pub(crate) const PAGE_SIZES: &[usize] = &[PAGE_ALL, 4, 8, 12, 16, 24];

/// A page size meaning "however many there are".
pub(crate) const PAGE_ALL: usize = 0;

/// Which mixer a window is showing. Part of the window's identity, so two
/// mixers are two windows and the layout remembers each.
pub(crate) type MixViewId = MixId;

/// The id the mixer a fresh workspace ships with gets, and the one a stored
/// window falls back to when its identifier will not parse.
///
/// The one mixer identifier that is *not* drawn at random, and it has to be:
/// the shipped arrangement is worked out from nothing, by every browser that
/// joins a session before anything has been stored, and two of them inventing a
/// number each would be two mixers where the arrangement says one.
///
/// It is not special in any other way. Every mixer can be closed, including this
/// one: the toolbar is where another is opened from, so there is always a
/// way back even from an empty workspace, and a first mixer that could not be
/// closed was a tab you had to keep whether or not it was the one you wanted.
pub(crate) const FIRST_VIEW: MixViewId = MixViewId::new(1);

/// The run of strips a [`StripKey`] is ordered within. Only strips sharing one
/// can be dropped on each other, and each is paged separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    Ports(Direction),
    Buses,
    Dcas,
    /// The control ports and the feedback ports, both sides in one run.
    ///
    /// **One group for two directions, where a channel gets one each.** The
    /// reason is what the run is *for*: an input and an output of the desk are
    /// two ends of the signal path and are read at opposite ends of the
    /// surface, where a control port and a feedback port are two halves of one
    /// conversation with one surface. Splitting them would put the ear and the
    /// mouth of one keyboard in different sections.
    Control,
}

impl Group {
    /// The icon this run of strips is known by, wherever it is named.
    ///
    /// One answer rather than one per surface, for the same reason
    /// [`WindowKind::icon`] is one: a run of strips and the window that shows the
    /// same thing wearing different pictures is two names for one idea.
    ///
    /// A port's is asked of the links window rather than repeated here, so that
    /// what the mixer calls its inputs and what the patchbay calls the same side
    /// of the graph cannot drift apart.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Group::Ports(direction) => WindowKind::Graph(GraphFilter::side(direction)).icon(),
            // Sources summed into one signal, which is the whole of what a bus
            // is.
            Group::Buses => "square-3-stack-3d",
            // A set of strips ridden together. Not a fader: a DCA carries no
            // signal, only the strips under it.
            Group::Dcas => "rectangle-group",
            // The same picture the strip dialog's control toggle wears, since
            // it is the same thing being named.
            Group::Control => "adjustments-horizontal",
        }
    }

    /// The same tokens a [`StripKey`] spells its own kind with, for the reason
    /// [`Feeding`] reuses them: this names one run of strips, and a second
    /// spelling of "the input ports" in one payload is a second thing to keep in
    /// step.
    fn to_token(self) -> &'static str {
        match self {
            Group::Ports(Direction::Input) => "pi",
            Group::Ports(Direction::Output) => "po",
            Group::Buses => "b",
            Group::Dcas => "d",
            Group::Control => "c",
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
            "c" => Group::Control,
            _ => return None,
        })
    }

    /// How long the run this group is ordered within is, counted over exactly
    /// what [`StripKey::index`] counts positions in.
    pub(crate) fn run_len(self, global: &Global) -> usize {
        match self {
            // **The control ports are not counted here**, and that is what
            // keeps a strip in one run: they are their own group, so a port
            // that is one is in that run and in no other.
            Group::Ports(direction) => global
                .ports()
                .borrow()
                .values()
                .filter(|p| p.direction == direction && !p.control_port)
                .count(),
            Group::Buses => global.buses().borrow().values().count(),
            Group::Dcas => global.dcas().borrow().values().count(),
            Group::Control => global
                .ports()
                .borrow()
                .values()
                .filter(|p| p.control_port)
                .count(),
        }
    }
}

/// What one mixer's inputs section has been given over to, when it has been.
///
/// Every one of these is the same gesture — a strip asking "what is on the other
/// end of me?" and getting the answer where the inputs were — and they differ
/// only in what the button on each strip beside the answer does when pressed.
///
/// **A DCA is its own variant and not a route**, because it is not one: a DCA
/// carries no signal, so nothing flows either way through it, and the strips
/// under it are an assignment rather than a wiring. It has one reading where
/// every other strip has two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feeding {
    /// The strips a DCA rides.
    Dca(DcaId),
    /// What feeds a strip, or what it feeds. The [`Flow`] says which.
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
    ///
    /// A route is that token behind an arrow saying which way it is being read.
    /// A DCA carries none, which is also what tells the two apart on the way
    /// back in.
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
            // No arrow is a DCA's assignments, which is the one reading with no
            // direction to it. A payload from before routes had a direction
            // spelled a bus here and meant its sends, so that is what it still
            // reads as.
            _ => {
                return match StripKey::from_token(token)? {
                    StripKey::Dca(id) => Some(Feeding::Dca(id)),
                    key @ StripKey::Bus(_) => Some(Feeding::Routes(key, Flow::Receives)),
                    StripKey::Port(..) => None,
                };
            }
        };

        match StripKey::from_token(rest)? {
            // A DCA is never a route; see the type's own note.
            StripKey::Dca(_) => None,
            key => Some(Feeding::Routes(key, flow)),
        }
    }
}

/// Where a dragged strip would land, and so what a release would mean.
///
/// A strip is a place to land *beside*; a page is a place to land at the *end*
/// of. One value rather than one per kind of target, because a drag is over
/// exactly one thing and two of them would have to be kept from both being
/// set, which is precisely what would happen with the strips answering for
/// themselves and the page column answering for itself.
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

/// A strip being dragged across the surface, and where it would land.
///
/// Both halves together, unlike [`crate::ui::Carry`], which deliberately keeps
/// what an effect is *over* out of the shared value: a chain gap is redrawn by
/// the one rail under the pointer, and that rail is the component the pointer
/// is in. The strip a drag is over is a *sibling* of the strip being dragged,
/// so neither of them can hold it alone.
///
/// It moves when the drag reaches a different place, not on every `dragover`
/// (see [`MixView::drag_over`]), so what this costs is a render per place
/// aimed at rather than one per pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Drag {
    /// The strip that was picked up.
    pub(crate) source: StripKey,
    /// Where it would land if it were let go now.
    pub(crate) landing: Option<Landing>,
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

    /// Where this strip stands within its own run, counting only the strips it
    /// is ordered against.
    pub(crate) fn index(self, global: &Global) -> Option<usize> {
        match self {
            StripKey::Port(direction, port_id) => global
                .ports()
                .borrow()
                .values()
                .filter(|p| p.direction == direction)
                .position(|p| p.id == port_id),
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
    ///
    /// One place rather than one per kind of drop: a strip dropped on another
    /// and a strip dropped on a page differ in the distance they are given, not
    /// in what is done with it.
    pub(crate) fn reorder(self, global: &Global, delta: i32) {
        match self {
            StripKey::Port(direction, port_id) => global.reorder_port(direction, port_id, delta),
            StripKey::Bus(bus_id) => global.reorder_bus(bus_id, delta),
            StripKey::Dca(dca_id) => global.reorder_dca(dca_id, delta),
        }
    }

    /// Take this strip off the mixer entirely.
    ///
    /// A send is not named here and never can be: its key is the key of the
    /// input port feeding it, so removing one in the sends section removes the
    /// same port the inputs column would. That is the point of a send strip
    /// carrying its source's key rather than one of its own; see
    /// [`crate::components::StripTarget`].
    pub(crate) fn remove(self, global: &Global) {
        match self {
            StripKey::Port(direction, port_id) => global.remove_port(direction, port_id),
            StripKey::Bus(bus_id) => global.remove_bus(bus_id),
            StripKey::Dca(dca_id) => global.remove_dca(dca_id),
        }
    }

    /// Shared with [`crate::components::ControlAddress`], which names a control
    /// on a strip and so has to name the strip: a second spelling of a port id
    /// in a stored payload is a second thing to keep in step with the tables.
    pub(crate) fn to_token(self) -> String {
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
    pub(crate) fn from_token(token: &str) -> Option<Self> {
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

/// The other half of [`shown`]: a group that is on show is what a payload
/// saying nothing about it reads as, so saying it is what there is no reason to
/// write. Its own predicate rather than [`is_default`], because the default here
/// is not `bool`'s.
fn is_shown(value: &bool) -> bool {
    *value
}

/// JSON envelope for one view.
///
/// Kebab-case, like the layout beside it and every other key livemix stores.
/// Declared on the type so a field added later is spelled the same as the ones
/// around it without anybody having to remember.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredView {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    name: String,
    /// Added without a version bump, for the reason `pages` above was: a payload
    /// written before it existed has none, reads as [`api::Color::EMPTY`], and
    /// that is exactly the mixer [`auto_color`] answers for. There is nothing an
    /// older build could read wrongly either — it did not read this field and
    /// drew no colour at all, which is the state it is already in.
    #[musli(default, skip_encoding_if = is_default)]
    color: api::Color,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    show_inputs: bool,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    show_outputs: bool,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    show_buses: bool,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    show_dcas: bool,
    /// **Off unless somebody says otherwise**, unlike every group beside it,
    /// and `is_default` rather than `is_shown` for the same reason: what an
    /// arrangement written before this existed meant is a mixer *not* showing
    /// control ports, because it had none to show.
    ///
    /// A control port is patched rather than mixed, so the surface is not where
    /// it is worked on — the routing matrix is. This section is where it can be
    /// looked at, which is a thing to unfold when it is wanted rather than a
    /// run of strips standing among the channels with nothing on them to move.
    #[musli(default, skip_encoding_if = is_default)]
    show_control: bool,
    #[musli(default, skip_encoding_if = is_default)]
    page_size: usize,
    #[musli(default, skip_encoding_if = is_default)]
    hidden: Vec<String>,
    /// Which strip this view's inputs section has been given over to, as the
    /// token in [`Feeding::to_token`]. Absent is the section showing its inputs,
    /// which is also what a build that has never written this reads.
    #[musli(default, skip_encoding_if = is_default)]
    feeding: Option<String>,
    /// Which page each run of strips is turned to, by [`Group::to_token`]. A
    /// group on its first page is simply absent, which is what a build that has
    /// never written this reads and what turning back to the first page writes.
    #[musli(default, skip_encoding_if = is_default)]
    pages: BTreeMap<String, usize>,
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
    /// What this mixer is drawn in wherever it is *named* — the rows of the
    /// windows menu and the glyph on its own tab.
    ///
    /// [`api::Color::EMPTY`] is the never-chosen sentinel every other colour in
    /// livemix uses, and here it does more than mean "unstyled": it means the
    /// colour is [`auto_color`]'s, worked out from the identifier. So a mixer
    /// has a colour from the moment it exists, which is what makes a run of
    /// unnamed ones tellable apart at all — the same complaint a surface's
    /// colour answers, and now the same menu it is answered in.
    pub(crate) color: api::Color,
    pub(crate) show_inputs: bool,
    pub(crate) show_outputs: bool,
    pub(crate) show_buses: bool,
    pub(crate) show_dcas: bool,
    /// Whether the control and feedback ports are unfolded; see the stored
    /// field of the same name. Off by default, which is the whole point of it.
    pub(crate) show_control: bool,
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
    /// What this view's inputs section has been given over to, when it has been.
    ///
    /// Stored with the rest of what the view shows rather than kept as
    /// interaction state beside the lock and the drag, because it is not a
    /// gesture: a mixer given over to a bus's sends is being *used* that way for
    /// as long as that bus is being worked on, and a surface that came back
    /// showing its inputs instead is a surface that forgot what it was set to.
    /// The lock is the opposite case: a mode that outlives the session it was
    /// needed in is a mode nobody remembers turning on.
    pub(crate) feeding: Option<Feeding>,
    /// Which page each run of strips is turned to. Absent is the first page.
    ///
    /// Stored with the rest of what the view shows, for the reason `feeding` is:
    /// a session is one arrangement looked at from however many screens are on
    /// it, and a page turned on one of them is part of that arrangement rather
    /// than a fact about the browser it was turned in.
    pub(crate) pages: BTreeMap<Group, usize>,
}

impl Default for MixConfig {
    #[inline]
    fn default() -> Self {
        Self {
            name: String::new(),
            color: api::Color::EMPTY,
            // The ports on either side and the strip of every bus: the whole
            // signal path at a glance, without the routes inside each bus.
            show_inputs: true,
            show_outputs: true,
            show_buses: true,
            show_dcas: true,
            // Folded away: what a control port carries is no part of the mix,
            // so it is not part of the signal path somebody reads across this
            // surface.
            show_control: false,
            page_size: PAGE_ALL,
            hidden: BTreeSet::new(),
            feeding: None,
            pages: BTreeMap::new(),
        }
    }
}

impl MixConfig {
    /// A mixer given over to one bus's or DCA's sends, and to nothing else.
    ///
    /// This is what pressing a bus's sources button now opens, in place of
    /// giving *this* mixer's inputs section over to it: the sends are then a
    /// panel beside the surface rather than a section that displaced the inputs
    /// the hand was already on, and closing them puts nothing back because
    /// nothing was taken away. Every other group is off, since a mixer holding
    /// one bus's sends and the whole of the desk beside them is the surface
    /// again with an extra section.
    pub(crate) fn sends(feeding: Feeding) -> Self {
        Self {
            feeding: Some(feeding),
            show_inputs: true,
            show_outputs: false,
            show_buses: false,
            show_dcas: false,
            show_control: false,
            ..Self::default()
        }
    }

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

    /// Which page one run of strips is turned to.
    ///
    /// Clamped by the caller rather than here: strips come and go without
    /// anybody turning a page, and where the run has shrunk past where this
    /// points, what the surface should show is its last page rather than
    /// nothing, which is a question about how many strips there are now, and
    /// this does not know.
    #[inline]
    pub(crate) fn page(&self, group: Group) -> usize {
        self.pages.get(&group).copied().unwrap_or(0)
    }

    /// The same view with one run turned to `page`.
    ///
    /// The first page is stored as *nothing*, since that is what a run nobody
    /// has turned already reads as. Two spellings of the same page would be two
    /// payloads for one arrangement.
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
    ///
    /// Only the aim moves: the pages are turned back, since a run of one strip's
    /// routes and a run of another's are different runs and page three of the
    /// first says nothing about the second — the same reason `with_page_size`
    /// clears them. What the view *shows* and what it hides is kept, because it
    /// is the same panel being read.
    pub(crate) fn with_feeding(&self, feeding: Feeding) -> Self {
        Self {
            feeding: Some(feeding),
            pages: BTreeMap::new(),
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
    ///
    /// Every group starts again from the first page: the strip that was in front
    /// of you is on a different page now, and there is no sensible page to be on
    /// if it is not that one. Hiding a group is not this (the strips have not
    /// moved, only the groups around them), so it leaves the pages alone.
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

    /// The strips one page holds, as they are numbered on the surface: 1-based,
    /// and the end is what the page actually holds rather than what it has room
    /// for: a page is named after the strips on it, and a last page reading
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
            version: MIX_VERSION,
            name: self.name.clone(),
            color: self.color,
            show_inputs: self.show_inputs,
            show_outputs: self.show_outputs,
            show_buses: self.show_buses,
            show_dcas: self.show_dcas,
            show_control: self.show_control,
            page_size: self.page_size,
            hidden: self.hidden.iter().map(|k| k.to_token()).collect(),
            feeding: self.feeding.map(|feeding| feeding.to_token()),
            pages: self
                .pages
                .iter()
                .map(|(&group, &page)| (group.to_token().to_owned(), page))
                .collect(),
        }
    }

    fn from_stored(stored: StoredView) -> Self {
        Self {
            name: stored.name,
            color: stored.color,
            show_inputs: stored.show_inputs,
            show_outputs: stored.show_outputs,
            show_buses: stored.show_buses,
            show_dcas: stored.show_dcas,
            show_control: stored.show_control,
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
        }
    }
}

/// Every mixer view this session has stored.
///
/// Empty is a perfectly ordinary set, and it is what a session that has never
/// arranged anything holds: which mixers are *on screen* is what the windows
/// say, and this only holds what each of them is showing; an unstored one
/// reads its defaults through [`Self::get`]. It used to invent the first view
/// so that a counter had somewhere to count from, and that is gone with the
/// counter; inventing one now would be a row written for a mixer nobody made,
/// which the windows menu would then offer and ask before removing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct MixConfigs {
    views: BTreeMap<MixViewId, MixConfig>,
}

impl MixConfigs {
    // There is no one key these are stored under: each view is `mix[<id>]`, and
    // `api::mix_key` is where that is spelled. See `MixConfigs::encode`.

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

    /// The view given over to routes, if there is one.
    ///
    /// **One view, whatever it is aimed at.** A press naming a strip's routes is
    /// a press naming what to *look at*, and the answer is the same panel with
    /// something else in it — exactly what `WindowKind::same_window` says for the
    /// routing, rules and links windows, and it arrives here for free because a
    /// mixer window is named after its view. One per (strip, direction) is a
    /// stored `mix[0x…]` row and a `window[0x…]` row for every strip a hand has
    /// ever pressed, each with a page size and a set of hidden strips nobody
    /// chose, and a column of tabs that grows for as long as the desk is worked
    /// on.
    ///
    /// **Found rather than remembered**, which is the same rule
    /// `ui::window::WindowManager::find` keeps for windows: the view *is* the one
    /// showing routes, so there is nowhere else for "which mixer is that" to be
    /// written and nothing that can come to disagree with it. The lowest id wins
    /// where somehow there are two, so the answer does not depend on the order a
    /// map happens to iterate in.
    pub(crate) fn sends(&self) -> Option<MixViewId> {
        self.views
            .iter()
            .filter(|(_, config)| config.feeding.is_some())
            .map(|(&id, _)| id)
            .min()
    }

    /// The id a new view takes.
    ///
    /// Drawn at random rather than counted up from the highest, exactly as a
    /// window's is and for the same reason; see [`crate::ui::random_u64`]. What
    /// counting cost here was worse than a clash between two screens, because a
    /// mixer's settings are keyed by this: closing the second tab and opening
    /// another handed the new one `mix[2]` again, so it came up wearing the
    /// hidden strips and the page size of the mixer that was closed.
    ///
    /// Neither the empty identifier nor one already in use is handed out, for
    /// the reason the window draw refuses them: `0x0` means nothing everywhere
    /// else, and a repeat would be the very inheritance this is here to stop.
    pub(crate) fn new_id(&self) -> MixViewId {
        loop {
            let id = MixId::new(crate::ui::random_u64());

            if !id.is_empty() && !self.views.contains_key(&id) {
                return id;
            }
        }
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
    ///
    /// One view rather than all of them: each is stored under `mix[<id>]`, so a
    /// page turned or a strip hidden in one mixer writes that mixer's row and
    /// announces that mixer. Held together, every one of those restated the
    /// arrangement of every tab the session had and handed all of it to every
    /// other screen; and a mixer this build could not read cost the session all
    /// of its mixers rather than the one.
    pub(crate) fn decode(value: &api::Value) -> Option<MixConfig> {
        let stored: StoredView = value.decode()?;

        if stored.version != MIX_VERSION {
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
///
/// Everything here that is not a stored setting is *transient interaction
/// state*, and it is here rather than inside the mixer because the strips are
/// what read it. A strip is told only which fader it is; what section it has
/// been drawn into, whether the surface is unlocked and whether a drag is over
/// it are all questions it asks of this. That is what lets a strip be handed a
/// target and nothing else; see [`crate::components::StripTarget`].
#[derive(Clone, PartialEq)]
pub(crate) struct MixView {
    configs: Rc<MixConfigs>,
    /// The views that are unlocked, by id. A set rather than one flag, because
    /// the lock belongs to the mixer whose pencil was pressed: what it guards is
    /// that mixer's own arrangement, and two mixers can be on screen at once:
    /// one unlocked to be rearranged beside another being mixed on.
    editing: Rc<BTreeSet<MixViewId>>,
    /// The strip being dragged, and where it would land.
    ///
    /// One of them for every mixer rather than one each, because there is one
    /// hand. It also means a strip can be dragged from one mixer onto another:
    /// the run a strip is ordered within is the model's and not the view's, so a
    /// drop across two windows is the same move it would have been in either.
    drag: Option<Drag>,
    set_configs: Callback<MixConfigs>,
    set_editing: Callback<(MixViewId, bool)>,
    set_drag: Callback<Option<Drag>>,
}

impl MixView {
    pub(crate) fn new(
        configs: Rc<MixConfigs>,
        editing: Rc<BTreeSet<MixViewId>>,
        drag: Option<Drag>,
        set_configs: Callback<MixConfigs>,
        set_editing: Callback<(MixViewId, bool)>,
        set_drag: Callback<Option<Drag>>,
    ) -> Self {
        Self {
            configs,
            editing,
            drag,
            set_configs,
            set_editing,
            set_drag,
        }
    }

    /// One view's settings.
    #[inline]
    pub(crate) fn config(&self, id: MixViewId) -> MixConfig {
        self.configs.get(id)
    }

    /// What one view is called, which is simply "the mixer" until it is named.
    ///
    /// It used to be numbered by its place in the set once there was more than
    /// one, and that place is no longer anything to name a tab after: an
    /// identifier is *drawn* rather than counted, so the order the set falls in
    /// says nothing about when a mixer was made, and opening a third renumbered
    /// the two already on screen. A tab that renames itself because a different
    /// tab was opened is worse than two tabs alike; and naming one is a press
    /// away, which is the answer to telling them apart.
    pub(crate) fn name_of(&self, id: MixViewId, l10n: &L10n) -> AttrValue {
        let config = self.configs.get(id);

        if !config.name.is_empty() {
            return AttrValue::from(config.name);
        }

        l10n.text("mix-untitled")
    }

    /// **What tells two unnamed mixers apart**, which is the whole reason a
    /// mixer has a colour: [`Self::name_of`] answers *Mixer* for every one of
    /// them, so a menu offering three of them offered the same row three times.
    ///
    /// The stored colour, or the one the identifier gives it. Resolved here and
    /// nowhere else, so a swatch in the windows menu and the glyph on the
    /// mixer's own tab cannot come to disagree.
    pub(crate) fn color_of(&self, id: MixViewId) -> api::Color {
        let stored = self.configs.get(id).color;

        if stored != api::Color::EMPTY {
            return stored;
        }

        auto_color(id.get())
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
    ///
    /// There is exactly one mixer this is ever true of: [`FIRST_VIEW`], the one
    /// the shipped arrangement puts up, which is drawn from `DecodedLayout`'s
    /// default rather than made by a press and so has never been written down.
    /// [`MixView::set_config`] cannot close that gap — it compares against
    /// [`MixConfigs::get`], which answers the defaults for a row that is not
    /// there, so writing the defaults is exactly the write it drops.
    ///
    /// Called from `Mix::create`, which is where a mixer is first *drawn*: a
    /// mixer on screen exists, and that is the whole of the claim. Idempotent,
    /// so two browsers on one session write the same row once each and agree.
    pub(crate) fn ensure(&self, id: MixViewId) {
        if self.exists(id) {
            return;
        }

        self.set_configs
            .emit(self.configs.with(id, self.configs.get(id)));
    }

    /// Whether there is a mixer by this name at all.
    ///
    /// Asked of the *stored* set rather than of what is on screen: a mixer that
    /// is not open is still a mixer, which is the whole of what closing one now
    /// means. See [`crate::components::SurfaceView::exists`], which this is a
    /// copy of because the two are the same kind of thing.
    pub(crate) fn exists(&self, id: MixViewId) -> bool {
        self.configs.ids().contains(&id)
    }

    /// Every mixer the windows menu offers, which is every mixer *somebody
    /// made*.
    ///
    /// A view given over to a strip's routes is left out: it is a panel put up
    /// by pressing a strip's Feeds button rather than a mixer, there is one of
    /// it however many strips have been looked at, and it is named after
    /// whatever it is aimed at right now. Listing it would offer a row that
    /// renames itself, beside a bin that unmakes a panel the same press would
    /// put back. See [`MixConfigs::sends`], which is the one that finds it.
    pub(crate) fn listed(&self) -> Vec<MixViewId> {
        self.configs
            .ids()
            .into_iter()
            .filter(|&id| self.configs.get(id).feeding.is_none())
            .collect()
    }

    /// One view's arrangement as it is stored, which is what is handed to
    /// another session.
    ///
    /// The stored form and not the model: a session this client is not in is
    /// one it cannot write a model into, so what crosses is the payload the row
    /// already holds — see `Global::send_to_session`. `None` for a mixer with no
    /// row, which is a mixer nothing lists.
    #[inline]
    pub(crate) fn encode(&self, id: MixViewId) -> Option<api::Value> {
        self.configs.encode(id)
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

    /// Turn one run of strips to a page, in one view.
    ///
    /// The same edit as writing the config back, said where it is made: like
    /// [`Self::set_shown`], and unlike the page *size* beside it, which is set
    /// from the edit bar along with everything else the view holds.
    #[inline]
    pub(crate) fn set_page(&self, id: MixViewId, group: Group, page: usize) {
        self.set_config(id, self.configs.get(id).with_page(group, page));
    }

    /// The mixer showing routes, if there is one. See [`MixConfigs::sends`].
    #[inline]
    pub(crate) fn sends(&self) -> Option<MixViewId> {
        self.configs.sends()
    }

    /// The mixer given over to routes, aimed at `feeding` and made if there is
    /// none. The window that shows it is opened by the caller.
    ///
    /// **One window, re-aimed rather than one per strip.** A press naming a
    /// strip's routes navigates the panel that is already there, which is the
    /// same answer `Press::Retarget` gives the routing and rules windows; here it
    /// falls out of the view being found rather than counted, since a mixer
    /// window is named after its view. Everything about *where* that panel is —
    /// its dock, its place in the column, its size — is therefore kept across
    /// the press, which is the whole point: the run changed, not the panel.
    ///
    /// It writes as it answers, which is the only way round it can be: a view is
    /// a *stored* setting, and the window that will show it is named after the
    /// id this hands back, so a caller that opened the window first would be
    /// naming a mixer nothing had written yet. The write goes through
    /// `set_config` like every other change to a view, so it is applied here,
    /// announced here and sent, and the browser that pressed the button does not
    /// wait for the round trip to draw what it asked for.
    pub(crate) fn sends_view(&self, feeding: Feeding) -> MixViewId {
        if let Some(id) = self.sends() {
            let config = self.configs.get(id);

            // Only when it moved: a second press on the same strip is a press
            // asking to see what is already on screen, and writing the row again
            // would put a mixer's own settings through the transaction for it.
            if config.feeding != Some(feeding) {
                self.set_config(id, config.with_feeding(feeding));
            }

            return id;
        }

        let id = self.configs.new_id();
        self.set_configs
            .emit(self.configs.with(id, MixConfig::sends(feeding)));
        id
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
    ///
    /// A place the carried strip cannot land in clears the aim rather than
    /// keeping the last one lit: the pointer has left, and a target it is no
    /// longer over is a drop that would not happen. Nothing is emitted while
    /// the aim is unchanged, which is what keeps a `dragover` firing several
    /// times a second from being several renders a second.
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
    ///
    /// Only if it is still this one: the pointer leaves a place by entering the
    /// next, and the two events arrive in that order.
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
    ///
    /// The drag ends either way, which is why this is what a `drop` calls and
    /// not something it asks first: a release is the end of the gesture whether
    /// or not it moved anything. `None` means the drop was refused, and the
    /// caller has nothing to do.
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
    ///
    /// What the section was given over to goes with the rest of the view, since
    /// it is part of it. The lock has to be said separately, being the one thing
    /// about a mixer that is not stored: an id is never handed out twice, so a
    /// left behind one could not be inherited by the next mixer opened; but it
    /// says something about a mixer, and one naming a mixer that is not there is
    /// a statement about nothing.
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

    use super::{FIRST_VIEW, Flow, Group, MixConfig, MixConfigs, PAGE_ALL, StripKey, auto_color};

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
                MixId::new(4),
                MixConfig {
                    name: "Broadcast".to_owned(),
                    ..MixConfig::default()
                },
            );

        // A row each, so this is a round trip per view rather than one for the
        // set. A mixer this build cannot read costs that mixer and not the rest
        // of them, which is the point of the split.
        let read = MixConfigs::from_rows(configs.ids().into_iter().map(|id| {
            let payload = configs.encode(id).expect("a stored view");
            (id, MixConfigs::decode(&payload).expect("decodes"))
        }));

        assert_eq!(read, configs);
        assert_eq!(read.get(FIRST_VIEW).hidden, hidden);
        assert_eq!(read.ids(), vec![FIRST_VIEW, MixId::new(4)]);
        assert_eq!(MixConfigs::decode(&stored("{\"version\":999}")), None);
        assert!(
            configs.encode(MixId::new(9)).is_none(),
            "a view that is not stored"
        );
    }

    /// Every key is kebab-case, which is the one thing about the payload that
    /// cannot be seen from the types: `musli` spells these, and a field added
    /// without the rename on the container goes out in Rust's spelling and is
    /// read back by nothing.
    #[test]
    fn a_stored_view_spells_its_keys_in_kebab_case() {
        // Every field is moved off its default, because one at its default is
        // deliberately *not* written, so a view built any other way would be
        // asserting that keys nobody stored are spelled correctly.
        let configs = MixConfigs::default().with(
            FIRST_VIEW,
            MixConfig {
                show_inputs: false,
                show_outputs: false,
                show_buses: false,
                show_dcas: false,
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
    /// view *shows*, so it is stored with the rest of it: a surface that came
    /// back showing its inputs is a surface that forgot what it was set to.
    #[test]
    fn send_to_fader_survives_the_round_trip() {
        for feeding in [
            // Every reading there is: a DCA's assignments, and each of the four
            // ways a strip's routes can be looked at. The *direction* is the
            // part worth asserting — a token that stored only which strip would
            // read a mixer showing what a bus sends back as what feeds it.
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

        // The first page is stored as nothing at all, since that is already
        // what a run nobody has turned reads as. Two spellings of one page
        // would be two payloads for one arrangement.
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
        let payload = r#"{"version":3,"pages":{"pi":2,"zz":9}}"#;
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

        // A row that says nothing but its version is a mixer showing
        // everything, which is what a tab nobody has narrowed is.
        let read = MixConfigs::decode(&stored(r#"{"version":3}"#)).expect("decodes");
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

    /// Nothing is invented to fill a set out: not the first view, not a view
    /// whose row has not arrived. A mixer that was unmade is gone, and a set
    /// built without it must not put it back on the next join.
    ///
    /// What stops the *next* mixer inheriting an unmade one's arrangement is no
    /// longer anything here: [`MixConfigs::new_id`] draws, so there is no
    /// counter to be tested for reuse.
    #[test]
    fn nothing_is_invented_to_stand_in_for_a_view_that_is_not_stored() {
        assert!(MixConfigs::default().ids().is_empty());
        assert!(MixConfigs::from_rows([]).ids().is_empty());

        // Unstored still reads as a mixer showing everything, which is what a
        // window opened before its row is written draws.
        assert_eq!(MixConfigs::default().get(FIRST_VIEW), MixConfig::default());
    }

    /// **A colour nobody chose is not written down**, and is not
    /// [`api::Color::EMPTY`] on screen either: that is the never-chosen
    /// sentinel, and what it means for a mixer is the colour its identifier
    /// gives it. Same rule, same wording, as a surface's — the two runs stand in
    /// one menu, so they share [`auto_color`] and must not drift apart.
    #[test]
    fn a_colour_nobody_chose_is_not_written_down() {
        let configs = MixConfigs::default().with(FIRST_VIEW, MixConfig::default());
        let payload = json(&configs, FIRST_VIEW);

        assert!(
            !payload.contains("color"),
            "a colour nobody chose was written down: {payload}"
        );

        // Distinct from `EMPTY`, which is what the row holds: an identifier with
        // no colour against it still draws as something.
        assert_ne!(auto_color(FIRST_VIEW.get()), api::Color::EMPTY);

        // And it is the identifier's, not the position's: two mixers made one
        // after the other are the case the whole colour exists for.
        assert_ne!(
            auto_color(FIRST_VIEW.get()),
            auto_color(MixId::new(0x20).get())
        );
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
    ///
    /// There is one of it however many strips have been looked at, it is named
    /// after whatever it is aimed at right now, and it goes with its window —
    /// so a row for it would rename itself, beside a bin that unmakes a panel
    /// the next Feeds press would put straight back.
    ///
    /// Asserted on the set rather than on [`MixView::listed`], which needs the
    /// context a browser provides; the filter is the same one.
    #[test]
    fn a_routes_panel_is_not_offered_as_a_mixer() {
        let routes = MixId::new(0x20);

        let configs = MixConfigs::default()
            .with(FIRST_VIEW, MixConfig::default())
            .with(
                routes,
                MixConfig::sends(super::Feeding::Routes(
                    StripKey::Bus(api::BusId::new(1)),
                    Flow::Receives,
                )),
            );

        assert_eq!(configs.ids(), vec![FIRST_VIEW, routes]);
        assert_eq!(configs.sends(), Some(routes));

        let listed = configs
            .ids()
            .into_iter()
            .filter(|&id| configs.get(id).feeding.is_none())
            .collect::<Vec<_>>();

        assert_eq!(listed, vec![FIRST_VIEW]);
    }
}
