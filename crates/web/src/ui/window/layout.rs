//! The workspace's own persistence: reading the stored layout back into
//! windows on load, and writing what has changed back out as it happens.

use std::collections::{BTreeSet, HashMap};

use api::ChainHost;
use api::crossing::Endpoints;

use crate::error::{Error, Message};

use super::{
    DecodedLayout, DockSide, LAYOUT_KEY, LAYOUT_SCOPE, RoutingEnd, RulesFilter, WinUi, WindowKind,
    WindowManager, decode_dock, decode_layout, decode_window, encode_dock, encode_layout,
};

impl WindowManager {
    /// Give a previously untouched docked window an entry of its own before
    /// another interaction (focus or minimize) makes it a persisted one.
    pub(super) fn remember_docked_geometry(&mut self, _: api::WindowId) -> bool {
        false
    }

    /// The surface this machine ships with, which is not the same on a
    /// satellite; see [`DecodedLayout::shipped`].
    pub(super) fn shipped(&self) -> DecodedLayout {
        DecodedLayout::shipped(self.global.server().borrow().satellite)
    }

    pub(super) fn apply_layout(&mut self, layout: DecodedLayout) {
        self.windows = layout.windows;
        self.dock_widths = layout.dock_widths;
        self.publish_open();
    }

    /// Read the workspace back out of the session's settings.
    pub(super) fn load_layout(&mut self) {
        let (layout, windows, docks) = {
            let configs = self.global.session_configs().borrow();

            let layout = configs.get(&LAYOUT_KEY).cloned();

            let windows = configs
                .iter()
                .filter_map(|(key, payload)| Some((api::window_of(key)?, payload.clone())))
                .collect::<Vec<_>>();

            let docks = configs
                .iter()
                .filter_map(|(key, payload)| Some((api::dock_of(key)?, payload.clone())))
                .collect::<Vec<_>>();

            (layout, windows, docks)
        };

        let Some(layout) = layout else {
            self.stored.borrow_mut().clear();
            self.layout_payload = None;
            return;
        };

        let mut next = HashMap::new();
        let mut stored = HashMap::new();
        let mut by_kind = HashMap::new();
        let mut duplicates = Vec::new();

        let mut windows = windows;
        windows.sort_by_key(|(id, _)| *id);

        for (id, payload) in windows {
            let Some(window) = decode_window(&payload) else {
                continue;
            };

            if let Some(&first) = by_kind.get(&window.kind) {
                duplicates.push((id, first));
                continue;
            }

            by_kind.insert(window.kind, id);
            next.insert(id, window);
            stored.insert(id, payload);
        }

        for (id, first) in duplicates {
            tracing::debug!(
                ?id,
                ?first,
                "dropping a second window showing the same thing"
            );
            self.stored.borrow_mut().remove(&id);
            self.global.remove_config(api::window_key(id), LAYOUT_SCOPE);
        }

        if !decode_layout(&layout) {
            return;
        }

        for (side, payload) in docks {
            let Some(side) = DockSide::from_field(side) else {
                continue;
            };

            if self.dock_resize.map(|resize| resize.side) == Some(side) {
                continue;
            }

            let Some(percent) = decode_dock(side, &payload) else {
                continue;
            };

            let Some(index) = side.width_index() else {
                continue;
            };

            self.dock_widths[index] = percent;
        }

        for id in self.dirty.borrow().iter().copied() {
            let Some(window) = self.windows.get(&id) else {
                continue;
            };

            next.insert(id, window.clone());
        }

        let mine = self.stored.borrow();
        let changed = next.iter().any(|(id, window)| {
            mine.get(id) != stored.get(id) || self.windows.get(id) != Some(window)
        }) || self.windows.keys().any(|id| !next.contains_key(id));
        drop(mine);

        if changed {
            self.windows = next;
            self.publish_open();
        }

        *self.stored.borrow_mut() = stored;
        self.layout_payload = Some(layout);
    }

    /// Forget every closed window whose subject is gone.
    pub(super) fn prune(&mut self) -> bool {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        let gone = self
            .windows
            .iter()
            .filter(|(_, window)| !window.open)
            .filter(|(_, window)| match window.kind {
                WindowKind::Plugin(host, plugin) => {
                    let hosted = match host {
                        ChainHost::Port { id } => ports.get(&id).is_some(),
                        ChainHost::Bus { id } => buses.get(&id).is_some(),
                    };

                    !hosted
                        || !self
                            .global
                            .plugins()
                            .borrow()
                            .chain(host)
                            .iter()
                            .any(|p| p.id == plugin)
                }
                WindowKind::Rules(RulesFilter::Port(port)) => ports.get(&port).is_none(),
                WindowKind::Rules(RulesFilter::Link(link)) => {
                    self.global.graph_links().borrow().get(&link).is_none()
                }
                WindowKind::Rules(RulesFilter::Device(node)) => {
                    self.global.graph_nodes().borrow().get(&node).is_none()
                }
                WindowKind::Rules(RulesFilter::Crossing { port, end, .. }) => {
                    ports.get(&port).is_none()
                        || match end {
                            Endpoints::Node { id } => {
                                self.global.graph_nodes().borrow().get(&id).is_none()
                            }
                            Endpoints::Port { id } => {
                                self.global.graph_ports().borrow().get(&id).is_none()
                            }
                        }
                }
                WindowKind::Routing(filter) => {
                    let chain_gone = match filter.chain {
                        Some(ChainHost::Port { id }) => ports.get(&id).is_none(),
                        Some(ChainHost::Bus { id }) => buses.get(&id).is_none(),
                        None => false,
                    };

                    chain_gone
                        || [filter.from, filter.to]
                            .into_iter()
                            .filter_map(RoutingEnd::to_bus)
                            .any(|bus| buses.get(&bus).is_none())
                }
                WindowKind::Surface(surface) => !self.surfaces.exists(surface),
                WindowKind::Mix(view) => !self.view.exists(view),
                WindowKind::MixSettings(view) => !self.view.exists(view),
                WindowKind::SurfaceSettings(surface) => !self.surfaces.exists(surface),
                _ => false,
            })
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();

        drop(ports);
        drop(buses);

        if gone.is_empty() {
            return false;
        }

        for id in gone {
            self.forget(id);
        }

        true
    }

    /// Take one window's record away entirely: the window itself, the copy of
    /// the row this browser wrote, and the row.
    pub(super) fn forget(&mut self, id: api::WindowId) {
        self.windows.remove(&id);
        self.stored.borrow_mut().remove(&id);
        self.global.remove_config(api::window_key(id), LAYOUT_SCOPE);
    }

    /// Tell the app which kinds of window are open, which is what everything
    /// outside this manager reads.
    pub(super) fn publish_open(&self) {
        let open = self
            .windows
            .values()
            .filter(|window| window.open)
            .map(|window| window.kind)
            .collect::<BTreeSet<_>>();

        self.open_windows.set_open(open);
    }

    /// Write one window's row, and nothing else.
    fn persist_window(&mut self, id: api::WindowId) {
        let Some(window) = self.windows.get(&id) else {
            return;
        };

        let Some(payload) = window.encode() else {
            self.errors
                .emit(Error::new(Message::SavingLayout, "the window"));
            return;
        };

        if self.stored.borrow().get(&id) == Some(&payload) {
            return;
        }

        self.stored.borrow_mut().insert(id, payload.clone());
        self.global
            .set_config(api::window_key(id), payload, LAYOUT_SCOPE);
    }

    /// Write every window whose row has moved since it was last written.
    pub(super) fn persist_dirty(&mut self) {
        let dirty = std::mem::take(&mut *self.dirty.borrow_mut());

        if dirty.is_empty() {
            return;
        }

        self.persist_layout();

        for id in dirty {
            self.persist_window(id);
        }
    }

    /// Whether a window has been *put* somewhere other than where it opens,
    /// which is the one thing a restore has to undo and the only reason to offer
    /// one.
    pub(super) fn misplaced(&self, kind: WindowKind, ui: &WinUi) -> bool {
        if ui.floating {
            return !kind.opens_floating();
        }

        kind.opens_floating() || ui.dock != self.dock_for(kind)
    }

    /// Record that a hand has decided where this window goes, so opening it
    /// again leaves it there.
    pub(super) fn mark_arranged(&mut self, id: api::WindowId, arranged: bool) {
        if let Some(window) = self.windows.get_mut(&id)
            && window.ui.arranged != arranged
        {
            window.ui.arranged = arranged;
            self.dirty.borrow_mut().insert(id);
        }
    }

    /// Mark every window as needing its row written.
    pub(super) fn dirty_all(&mut self) {
        let ids = self.windows.keys().copied().collect::<Vec<_>>();
        self.dirty.borrow_mut().extend(ids);
    }

    pub(super) fn persist_layout(&mut self) {
        let Some(payload) = encode_layout() else {
            self.errors
                .emit(Error::new(Message::SavingLayout, "the arrangement"));
            return;
        };

        if self.layout_payload.as_ref() == Some(&payload) {
            return;
        }

        self.layout_payload = Some(payload.clone());
        self.global.set_config(LAYOUT_KEY, payload, LAYOUT_SCOPE);
    }

    /// Write one side dock's share, and only that side's.
    pub(super) fn persist_dock(&mut self, side: DockSide) {
        let (Some(field), Some(index)) = (side.field(), side.width_index()) else {
            return;
        };

        let Some(payload) = encode_dock(self.dock_widths[index]) else {
            self.errors
                .emit(Error::new(Message::SavingLayout, "the dock's share"));
            return;
        };

        self.persist_layout();

        self.global
            .set_config(api::dock_key(field), payload, LAYOUT_SCOPE);
    }
}
