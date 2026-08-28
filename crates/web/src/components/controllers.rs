//! What the browser knows about the desk's control surfaces.
//!
//! **One answer, read by several windows.** The routing matrix asks whether a
//! port is a surface's; the traffic window and the mapping list ask which
//! surface a message belongs to; the controllers page asks for all of it. All
//! three were about to work it out separately, which is how one decision stops
//! being one — the same fault `midi_devices` was written to end.
//!
//! # A port is a control port because a connection says so
//!
//! There is no flag to read. A MIDI port named by some controller's connection
//! is that surface's; one named by none is an ordinary MIDI channel. Which side
//! it is on is the port's own direction, so nothing here stores a copy of it.

use api::{Controller, ControllerId, Direction, MidiProtocol, PortId};

use crate::Global;

/// Every controller this desk holds, in the user's own order.
///
/// Ordered here rather than by each caller: it is *their* arrangement, and a
/// list that reshuffled between windows would be two answers to one question.
/// Ties broken by the identifier so two unordered controllers keep a stable
/// order between redraws.
pub(crate) fn controllers(global: &Global) -> Vec<(ControllerId, Controller)> {
    let mut held = global
        .configs()
        .borrow()
        .iter()
        .filter_map(|(key, value)| Some((Controller::id_of(key)?, Controller::decode(value)?)))
        .collect::<Vec<_>>();

    held.sort_by(|a, b| a.1.order.cmp(&b.1.order).then_with(|| a.0.cmp(&b.0)));
    held
}

/// Which controllers read what arrives on one port, and how each reads it.
///
/// **Every one of them**, because a port may be joined to several and each
/// reads it its own way — which is what the protocol living on the connection
/// is for.
#[allow(dead_code, reason = "the controllers page and the traffic window are the callers, and are their own items")]
pub(crate) fn controllers_of(
    global: &Global,
    port: PortId,
) -> Vec<(ControllerId, Controller, MidiProtocol)> {
    controllers(global)
        .into_iter()
        .filter_map(|(id, held)| {
            let protocol = held.protocol_of(port)?;
            Some((id, held, protocol))
        })
        .collect()
}

/// Whether any surface is joined to this port, which is the whole of what makes
/// it a control or feedback port.
pub(crate) fn is_connected(global: &Global, port: PortId) -> bool {
    controllers(global)
        .iter()
        .any(|(_, held)| held.protocol_of(port).is_some())
}

/// What one controller is joined to on one side of the desk.
///
/// `Input` is what it hears, `Output` what it is told on. Answered against the
/// ports rather than from the controller alone, because the side *is* the
/// port's direction.
#[allow(dead_code, reason = "the controllers page draws the two sides, and is its own item")]
pub(crate) fn side(
    global: &Global,
    held: &Controller,
    direction: Direction,
) -> Vec<(PortId, MidiProtocol)> {
    let ports = global.ports().borrow();

    held.connections
        .iter()
        .filter(|c| {
            ports
                .get(&c.port)
                .is_some_and(|port| port.direction == direction)
        })
        .map(|c| (c.port, c.protocol))
        .collect()
}

/// What to call a controller, wherever one is named without its row in hand.
///
/// What somebody called it, else the identifier — which is not a name and reads
/// like what it is, but a row with nothing in it is worse. There is no derived
/// middle answer the way a port has one: a surface is named by a person or not
/// at all, since what it is joined to may be several things or nothing.
pub(crate) fn label(id: ControllerId, held: &Controller) -> String {
    held.name.clone().unwrap_or_else(|| id.to_string())
}
