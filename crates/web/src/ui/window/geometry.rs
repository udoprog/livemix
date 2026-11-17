//! Drag, resize and dock geometry: the shapes a pointer interaction is
//! measured against, the constants they are clamped by, and the ordering a
//! dock's windows are kept in.

use crate::class;
use std::collections::HashMap;
use std::fmt;

use api::ValueExt;
use musli::{Decode, Encode};
use web_sys::HtmlElement;
use yew::NodeRef;

use super::{WinUi, Window, WindowKind, WindowManager};

/// Which of the three docks a window lives in when it is not floating.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum DockSide {
    Left,
    Center,
    #[default]
    Right,
}

impl DockSide {
    /// In the order they are laid out across the workspace.
    pub(super) const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    /// The order a drag is offered them in. The sides are asked first, so where a
    /// side's strip meets the centre's edge band the side wins.
    pub(super) const HIT_ORDER: [Self; 3] = [Self::Left, Self::Right, Self::Center];

    /// The class that places this dock in the workspace row.
    pub(super) fn class(self) -> &'static str {
        match self {
            DockSide::Left => class::WINDOW_DOCK_LEFT,
            DockSide::Center => class::WINDOW_DOCK_CENTER,
            DockSide::Right => class::WINDOW_DOCK_RIGHT,
        }
    }

    /// Which side of the centre this dock's seam is on. The centre has no seam
    /// of its own (it is bounded by the two the sides bring), so it answers
    /// with the left one rather than a third name nothing draws.
    pub(super) fn seam_class(self) -> &'static str {
        match self {
            DockSide::Right => class::WINDOW_DOCK_SEAM_RIGHT,
            DockSide::Left | DockSide::Center => class::WINDOW_DOCK_SEAM_LEFT,
        }
    }

    /// Where this dock keeps its stored width, if it has one. The centre has
    /// none: it is what the sides leave over, and a number of its own would be
    /// a second answer to a question already settled.
    pub(super) fn width_index(self) -> Option<usize> {
        match self {
            DockSide::Left => Some(0),
            DockSide::Center => None,
            DockSide::Right => Some(1),
        }
    }

    /// What this dock is called in the key its width is stored under, and the
    /// same answer read back. `None` for the centre, for the reason
    /// [`Self::width_index`] answers `None`: it has no width of its own to key.
    pub(super) fn field(self) -> Option<api::ConfigField> {
        match self {
            DockSide::Left => Some(api::ConfigField::Left),
            DockSide::Center => None,
            DockSide::Right => Some(api::ConfigField::Right),
        }
    }

    pub(super) fn from_field(field: api::ConfigField) -> Option<Self> {
        match field {
            api::ConfigField::Left => Some(DockSide::Left),
            api::ConfigField::Right => Some(DockSide::Right),
            _ => None,
        }
    }

    /// Whether a drag at this point over the workspace is asking to be docked
    /// here, given how far in from this dock's edges the drop region reaches.
    pub(super) fn contains_pointer(
        self,
        rect: &DragRect,
        x: f64,
        y: f64,
        near: f64,
        far: f64,
    ) -> bool {
        if !rect.contains(x, y) {
            return false;
        }

        match self {
            DockSide::Left => x <= rect.left + near,
            DockSide::Right => x >= rect.right - near,
            DockSide::Center => y <= rect.top + near || y >= rect.bottom - far,
        }
    }
}

impl fmt::Display for DockSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DockSide::Left => write!(f, "left"),
            DockSide::Center => write!(f, "center"),
            DockSide::Right => write!(f, "right"),
        }
    }
}

/// What a drag was taken hold of by, which is what the window hangs from while
/// it is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragFrom {
    Titlebar,
    Tab,
}

/// An in-progress titlebar drag.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drag {
    pub(super) id: api::WindowId,
    pub(super) from: DragFrom,
    pub(super) dx: f64,
    pub(super) dy: f64,
    pub(super) start_x: f64,
    pub(super) start_y: f64,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) undock: bool,
    pub(super) moved: bool,
}

/// A measured box, kept rather than asked for again.
#[derive(Debug, Clone, Copy)]
pub(super) struct DragRect {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl DragRect {
    /// `None` for an element that is not on screen: a `NodeRef` outlives the
    /// element it was set on, and a node taken out of the document measures
    /// zero.
    pub(super) fn of(node: &NodeRef) -> Option<Self> {
        let rect = node.cast::<HtmlElement>()?.get_bounding_client_rect();

        (rect.width() > 0.0 && rect.height() > 0.0).then_some(Self {
            left: rect.left(),
            top: rect.top(),
            right: rect.right(),
            bottom: rect.bottom(),
        })
    }

    pub(super) fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    pub(super) fn width(&self) -> f64 {
        self.right - self.left
    }

    pub(super) fn mid_x(&self) -> f64 {
        self.left + self.width() / 2.0
    }

    pub(super) fn mid_y(&self) -> f64 {
        self.top + (self.bottom - self.top) / 2.0
    }
}

/// The workspace as it stood when a drag began, and what every question the
/// drag asks of the screen is answered from.
#[derive(Debug, Clone)]
pub(super) struct DragLayout {
    pub(super) row: DragRect,
    pub(super) hit: HashMap<Group, DragRect>,
    pub(super) boxes: HashMap<Group, f64>,
    pub(super) tabs: HashMap<api::WindowId, f64>,
}

/// What one row of the window menu acts on.
#[derive(Debug, Clone, Copy)]
pub(super) struct Aim {
    pub(super) id: api::WindowId,
    pub(super) kind: WindowKind,
}

/// The edge or corner being used to resize a floating window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResizeEdges {
    pub(super) left: bool,
    pub(super) right: bool,
    pub(super) top: bool,
    pub(super) bottom: bool,
}

impl ResizeEdges {
    pub(super) const ALL: [(&'static str, Self); 8] = [
        ("north", Self::new(false, false, true, false)),
        ("south", Self::new(false, false, false, true)),
        ("west", Self::new(true, false, false, false)),
        ("east", Self::new(false, true, false, false)),
        ("north-west", Self::new(true, false, true, false)),
        ("north-east", Self::new(false, true, true, false)),
        ("south-west", Self::new(true, false, false, true)),
        ("south-east", Self::new(false, true, false, true)),
    ];

    pub(super) const fn new(left: bool, right: bool, top: bool, bottom: bool) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
        }
    }
}

/// An in-progress resize, measured from the geometry at pointer-down.
#[derive(Debug, Clone)]
pub(super) struct Resize {
    pub(super) id: api::WindowId,
    pub(super) edges: ResizeEdges,
    pub(super) start_x: f64,
    pub(super) start_y: f64,
    pub(super) start_ui: WinUi,
}

/// An in-progress drag of a side dock's inner edge.
#[derive(Debug, Clone, Copy)]
pub(super) struct DockResize {
    pub(super) side: DockSide,
    pub(super) start_x: f64,
    pub(super) start_percent: f64,
}

/// An in-progress drag of the divider between two stacks of a side dock.
#[derive(Debug, Clone, Copy)]
pub(super) struct StackResize {
    pub(super) side: DockSide,
    pub(super) index: usize,
    pub(super) start_y: f64,
    pub(super) start_shares: (f64, f64),
}

/// What a drag in progress is being offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DockTarget {
    Tab { group: Group, index: usize },
    Stack { side: DockSide, index: usize },
    Stay,
}

impl DockTarget {
    /// Which dock this drop would put the window in, when that is a dock at all.
    pub(super) fn side(self, manager: &WindowManager) -> Option<DockSide> {
        match self {
            DockTarget::Stay => None,
            DockTarget::Stack { side, .. } => Some(side),
            DockTarget::Tab { group, .. } => {
                let id = manager.group_members(group).first().copied()?;
                let ui = manager.ui(id);
                (!ui.floating).then_some(ui.dock)
            }
        }
    }
}

pub(super) const MIN_FLOATING_WIDTH: f64 = 352.0;
pub(super) const MIN_FLOATING_HEIGHT: f64 = 192.0;
pub(super) const MIN_DOCK_WIDTH: f64 = 320.0;
const MIN_MAIN_WIDTH: f64 = 240.0;

/// The workspace's own padding, on each side, and the gap it leaves between a
/// side dock and the centre. Both are `$padding` in the stylesheet.
const WORKSPACE_PADDING: f64 = 6.0;
const DOCK_GAP: f64 = 6.0;
pub(super) const DRAG_THRESHOLD: f64 = 3.0;

/// `MouseEvent::button` for the middle button, which closes a tab.
pub(super) const MIDDLE_BUTTON: i16 = 1;

/// And for the right one, which opens the window's menu.
pub(super) const SECONDARY_BUTTON: i16 = 2;

/// The share of the viewport a side dock has before anyone drags it. Explicit
/// rather than sized by content, which would move the first panel's edge every
/// time a second is opened.
pub(super) const DEFAULT_DOCK_PERCENT: f64 = 20.0;

/// How far in from its edge the centre offers itself as a drop, and the floor
/// under a side dock's own strip. See [`DockSide::contains_pointer`].
pub(super) const DOCK_EDGE: f64 = 36.0;

/// The least of a side dock one stack can be dragged down to.
pub(super) const MIN_STACK_PERCENT: f64 = 8.0;

/// How far in from its edge a side dock that is holding nothing offers itself.
pub(super) const EMPTY_DOCK_EDGE: f64 = 48.0;

/// The most of the viewport a window is given the first time it is popped out.
pub(super) const FIRST_FLOAT_SHARE: f64 = 0.75;

#[inline]
pub(super) fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

/// A side dock's share of the viewport after dragging its inner edge by `dx`.
pub(super) fn resized_dock(
    side: DockSide,
    start_percent: f64,
    dx: f64,
    viewport_width: f64,
) -> f64 {
    let width = viewport_width.max(1.0);
    let maximum = ((width - MIN_MAIN_WIDTH) / width * 100.0).clamp(1.0, 100.0);

    let minimum = (MIN_DOCK_WIDTH / width * 100.0).min(maximum);

    let moved = match side {
        DockSide::Left => dx,
        DockSide::Center | DockSide::Right => -dx,
    };

    (start_percent + moved / width * 100.0).clamp(minimum, maximum)
}

/// Whether a workspace `width` wide, padding included, is too narrow to stand
/// `sides` side docks at their least width beside a centre that can still be
/// used. One side needs 578px and both need 904px; below that a side dock can
/// only be had by taking the centre's width, so its windows are shown
/// maximized instead.
pub(super) fn too_narrow_for_docks(width: f64, sides: usize) -> bool {
    let needed = sides as f64 * (MIN_DOCK_WIDTH + DOCK_GAP) + MIN_MAIN_WIDTH;
    sides > 0 && width < needed + 2.0 * WORKSPACE_PADDING
}

/// How a side dock is divided between the stacks in it, as percentages in the
/// order they are drawn.
pub(super) fn stack_shares(shares: &[Option<f64>]) -> Vec<f64> {
    if shares.is_empty() {
        return Vec::new();
    }

    let held = shares.iter().flatten().sum::<f64>();
    let free = shares.iter().filter(|share| share.is_none()).count();
    let each = if free > 0 {
        ((100.0 - held) / free as f64).max(MIN_STACK_PERCENT)
    } else {
        0.0
    };

    let resolved = shares
        .iter()
        .map(|share| share.unwrap_or(each))
        .collect::<Vec<_>>();

    let total = resolved.iter().sum::<f64>();

    if total <= 0.0 {
        return vec![100.0 / resolved.len() as f64; resolved.len()];
    }

    resolved
        .into_iter()
        .map(|share| share / total * 100.0)
        .collect()
}

/// Where the divider between the stack at `index` and the one after it lands
/// after being dragged by `dy`, as the pair of shares those two stacks take.
pub(super) fn resized_stack(
    shares: &[f64],
    index: usize,
    dy: f64,
    height: f64,
) -> Option<(f64, f64)> {
    let (above, below) = (*shares.get(index)?, *shares.get(index + 1)?);
    let pair = above + below;
    let moved = dy / height.max(1.0) * 100.0;

    let low = MIN_STACK_PERCENT.min(pair / 2.0);
    let high = (pair - low).max(low);
    let above = (above + moved).clamp(low, high);

    Some((above, pair - above))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn viewport_size() -> (f64, f64) {
    let Some(window) = web_sys::window() else {
        return (1920.0, 1080.0);
    };

    let width = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(1920.0);
    let height = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(1080.0);
    (width, height)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn viewport_size() -> (f64, f64) {
    (1920.0, 1080.0)
}

/// One side dock's share of the viewport, as its own row.
pub(super) fn encode_dock(percent: f64) -> Option<api::Value> {
    api::value_of(&finite_or(percent, DEFAULT_DOCK_PERCENT))
}

pub(super) fn decode_dock(side: DockSide, value: &api::Value) -> Option<f64> {
    let percent = value.decode::<f64>()?;
    let percent = finite_or(percent, DEFAULT_DOCK_PERCENT);
    Some(resized_dock(side, percent, 0.0, viewport_size().0))
}

/// Every window there is, by identifier. The manager's own map, and the shape
/// every helper below works on.
pub(super) type Windows = HashMap<api::WindowId, Window>;

/// An identifier for a window that does not exist yet.
pub(super) fn new_window_id(windows: &Windows) -> api::WindowId {
    loop {
        let id = api::WindowId::new(crate::ui::random_u64());

        if !id.is_empty() && !windows.contains_key(&id) {
            return id;
        }
    }
}

/// An identifier for a tab group that does not exist yet, drawn like a window's
/// and refused for the same two reasons; see [`new_window_id`].
fn new_region_id(windows: &Windows) -> api::RegionId {
    loop {
        let id = api::RegionId::new(crate::ui::random_u64());

        let taken = windows.values().any(|window| window.ui.region == Some(id));

        if !id.is_empty() && !taken {
            return id;
        }
    }
}

/// One box of the workspace, whether it holds one window or several.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Group {
    Alone(api::WindowId),
    Tabbed(api::RegionId),
}

impl Group {
    /// The box this window is in.
    pub(super) fn of(id: api::WindowId, ui: &WinUi) -> Self {
        match ui.region {
            Some(region) => Group::Tabbed(region),
            None => Group::Alone(id),
        }
    }

    /// What a window joining this box is given, which is a region either way: a
    /// box that was one window becomes a region of two, and that is the only
    /// moment a region is ever made.
    pub(super) fn region(self, windows: &Windows) -> api::RegionId {
        match self {
            Group::Tabbed(region) => region,
            Group::Alone(_) => new_region_id(windows),
        }
    }
}

/// Put `id` after every known window and compact existing z values so repeated
/// clicks cannot grow the CSS z-index without bound.
pub(super) fn bring_to_front(windows: &mut Windows, id: api::WindowId) -> bool {
    let before = windows.clone();

    let Some(mut selected) = windows.remove(&id) else {
        return false;
    };

    let mut ordered = windows
        .iter()
        .map(|(&window_id, window)| (window_id, window.ui.z))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(window_id, z)| (*z, *window_id));

    for (z, (window_id, _)) in ordered.into_iter().enumerate() {
        if let Some(window) = windows.get_mut(&window_id) {
            window.ui.z = z as u32;
        }
    }

    selected.ui.z = windows.len() as u32;
    windows.insert(id, selected);

    *windows != before
}

/// Keep DOM order independent of stacking order. Docked windows do not overlap,
/// so moving a focused one in the DOM would put a different panel under the
/// pointer mid-click. Their explicit dock order changes only after a drop,
/// while floating windows use their inline `z-index`.
pub(super) fn sort_for_render(windows: &mut [(api::WindowId, Window)]) {
    windows.sort_by_key(|(id, window)| (window.ui.dock_order, *id));
}

/// Put the stack `id` is in at `index` in `side` and compact the order of every
/// window represented in that dock. `stacks` must contain the other stacks of
/// that dock, each as its windows in tab order, in their current order.
fn order_in_dock(
    windows: &mut Windows,
    side: DockSide,
    mut stacks: Vec<Vec<api::WindowId>>,
    carried: &[api::WindowId],
    index: usize,
) {
    for stack in &mut stacks {
        stack.retain(|window_id| !carried.contains(window_id));
    }

    stacks.retain(|stack| !stack.is_empty());

    let index = index.min(stacks.len());
    stacks.insert(index, carried.to_vec());

    for (dock_order, window_id) in stacks.into_iter().flatten().enumerate() {
        let Some(window) = windows.get_mut(&window_id) else {
            continue;
        };

        window.ui.dock = side;
        window.ui.dock_order = dock_order as u32;
    }
}

/// The same renumbering, for a window joining a stack that is already there
/// rather than standing up one of its own.
pub(super) fn order_in_stack(
    windows: &mut Windows,
    side: DockSide,
    mut stacks: Vec<Vec<api::WindowId>>,
    id: api::WindowId,
    stack: usize,
    index: usize,
) {
    for stack in &mut stacks {
        stack.retain(|window_id| *window_id != id);
    }

    let removed = stacks
        .iter()
        .take(stack)
        .filter(|stack| stack.is_empty())
        .count();

    stacks.retain(|stack| !stack.is_empty());

    let Some(target) = stacks.get_mut(stack.saturating_sub(removed)) else {
        return;
    };

    let index = index.min(target.len());
    target.insert(index, id);

    for (dock_order, window_id) in stacks.into_iter().flatten().enumerate() {
        let Some(window) = windows.get_mut(&window_id) else {
            continue;
        };

        window.ui.dock = side;
        window.ui.dock_order = dock_order as u32;
    }
}

/// Every window belonging to one dock, whatever it is doing on screen.
pub(super) fn docked_ids(windows: &Windows, side: DockSide) -> Vec<api::WindowId> {
    windows
        .iter()
        .filter(|(_, window)| window.ui.dock == side)
        .map(|(&id, _)| id)
        .collect()
}

/// Dock `carried` as a stack of its own at `index` in `side`.
pub(super) fn dock_window_at(
    windows: &mut Windows,
    side: DockSide,
    stacks: Vec<Vec<api::WindowId>>,
    carried: &[api::WindowId],
    index: usize,
) {
    order_in_dock(windows, side, stacks, carried, index);

    let alone = carried.len() == 1;

    for &id in carried {
        let Some(window) = windows.get_mut(&id) else {
            continue;
        };

        window.ui.floating = false;
        window.ui.maximized = false;

        if alone {
            window.ui.region = None;
        }

        window.ui.share = None;
    }
}

/// Select an insertion position from the midpoints of what is already in a
/// dock, which makes each half of a thing target the gap on that side.
pub(super) fn dock_insertion_index(pointer: f64, midpoints: &[f64]) -> usize {
    midpoints
        .iter()
        .position(|midpoint| pointer < *midpoint)
        .unwrap_or(midpoints.len())
}
