//! Standing up the port livemix listens to a control surface on.
//!
//! The mixer's half of this is [`crate::mixer::Ear`], which says why there is
//! one port per device and why what arrives on it is drained between cycles
//! rather than in one. This is the other half: making the port exist.
//!
//! # An ear is a port, and nothing else about it is a port
//!
//! It is on the livemix node, made by the same call and given the same
//! `application/control` parameters as a MIDI strip's port — and there the
//! resemblance stops. There is no row in `ports` behind it, no strip, no slot,
//! no entry in the mixer's channel index, and nothing that walks the desk can
//! reach it.
//! That is deliberate: a control surface occupying a strip would draw a fader,
//! appear in the routing matrix, and give somebody a way to reroute the thing
//! their mappings depend on.
//!
//! # Why it is reconciled rather than made on an event
//!
//! Which devices are surfaces is a *set*, kept in the config table, and what
//! has to be true afterwards is that the ears are exactly that set. An event
//! saying "this device changed" cannot say whether it changed *into* a surface
//! or out of one without reading the table anyway, and naming three devices in
//! one edit is three events and one desirable pass. So the event dirties a flag
//! and this compares.

use std::collections::HashMap;

use anyhow::Result;
use api::Signal;
use client::{ClientNodeId, Direction, Stream};
use protocol::prop;

use crate::SharedClient;
use crate::mixer::{PortIndex, Processor};

use super::Bridge;
use super::format::{WANTED_DEFAULT_RATE, add_port_params, format_dsp};

impl Bridge {
    /// Make the ears match the devices in the **Surface** role.
    ///
    /// Answers whether the node's own ports changed, which is what the caller
    /// folds into its one `node_updated` at the end of the pass — for the same
    /// reason every other port edit does: a node stated twice in one pass is a
    /// renegotiation nobody asked for.
    pub(super) fn reconcile_ears(
        &mut self,
        client: &SharedClient,
        mixer: &mut Processor,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<bool> {
        if !core::mem::take(&mut self.ears_dirty) {
            return Ok(false);
        }

        let wanted = {
            let shared = client.shared();

            shared
                .midi_surfaces()
                .into_iter()
                .map(|(id, device)| (id, device.name))
                .collect::<HashMap<_, _>>()
        };

        // Pinned to the graph clock exactly as a strip's port is. A sequence has
        // no rate of its own, but the parameter carries one and the two must
        // agree or nothing negotiates; see `add_port_params`.
        let rate = if mixer.graph_rate != 0 {
            mixer.graph_rate
        } else {
            WANTED_DEFAULT_RATE
        };

        let mut changed = false;
        let node = stream.node_mut(node_id)?;

        // Gone first, so a desk that swapped one surface for another does not
        // hold both sets of ports for a moment.
        self.ears.retain(|device, local| {
            if wanted.contains_key(device) {
                return true;
            }

            if node.ports.remove(Direction::Input, *local) {
                changed = true;
            }

            mixer.remove_ear(*device);
            false
        });

        for (device, name) in wanted {
            if self.ears.contains_key(&device) {
                continue;
            }

            let port = node.ports.insert(Direction::Input)?;
            port.props
                .insert(prop::FORMAT_DSP, format_dsp(Signal::Midi));
            add_port_params(port, rate, Signal::Midi)?;

            // Named for the device rather than for the port, because this is
            // what a patchbay shows somebody wiring one up by hand — and "the
            // desk's ear on the X-Touch" is the only description of it that
            // helps. No `audio.channel`: a sequence has no side to be on, which
            // is the rule `channel_props` states for a MIDI strip.
            let name = name.unwrap_or_else(|| device.to_string());
            port.props.insert(prop::PORT_NAME, &name);
            port.props.insert(prop::PORT_ALIAS, &name);

            let local = port.id;
            changed = true;

            // The transport index is the local port's, exactly as it is for
            // every other port on this node; see `Bridge::transport_index`.
            mixer.attach_ear(device, PortIndex::new(local.index() as u32));
            self.ears.insert(device, local);

            tracing::debug!(%device, ?local, "Listening to a control surface");
        }

        // A rule names the device, and an ear is what its links land on, so a
        // set that just moved is a set of links to ask for again.
        self.graph.dirty = true;

        Ok(changed)
    }
}
