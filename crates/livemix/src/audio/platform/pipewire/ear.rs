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
use api::{MidiDevice, MidiDeviceId, Signal};
use client::{ClientNodeId, Direction, GlobalId, GraphLinkObjectId, PortId, Stream};
use protocol::prop;

use crate::SharedClient;
use crate::mixer::{PortIndex, Processor};

use super::Bridge;
use super::format::{WANTED_DEFAULT_RATE, add_port_params, format_dsp};

/// One control surface's ear, as the graph side of the backend holds it.
pub(super) struct EarPort {
    /// The port on the livemix node.
    pub(super) local: PortId,
    /// What names the device out in the graph.
    ///
    /// Kept here rather than read back out of the config table every pass, so
    /// the link reconciliation — which runs whenever the *graph* moves, which
    /// is often — takes no lock. `reconcile_ears` is what keeps it current, and
    /// it runs whenever the setting behind it changes.
    pub(super) rule: api::Rule,
    /// The link to each external port the rule currently names, by that port's
    /// global id.
    ///
    /// Per external port because a rule matches *properties*, and a device that
    /// presents two MIDI ports matches twice; the same fan-out
    /// `GraphLinkReconciler::created` keeps for a stored rule.
    pub(super) links: HashMap<GlobalId, GraphLinkObjectId>,
    /// The port livemix *writes* to, for a surface with motors on it, and the
    /// links carrying it to the device. `None` where feedback is off.
    ///
    /// The ear's mirror in every respect — same node, same rule, same
    /// reconciliation — and made only when asked for, because a port that
    /// nothing will ever be written to is a row in every patchbay on the machine
    /// saying livemix has something to say to a surface that cannot listen.
    pub(super) mouth: Option<PortId>,
    pub(super) mouth_links: HashMap<GlobalId, GraphLinkObjectId>,
}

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
        self.ears.retain(|device, ear| {
            if wanted.contains_key(device) {
                return true;
            }

            if node.ports.remove(Direction::Input, ear.local) {
                changed = true;
            }

            if let Some(local) = ear.mouth
                && node.ports.remove(Direction::Output, local)
            {
                changed = true;
            }

            mixer.remove_ear(*device);
            mixer.remove_mouth(*device);
            false
        });

        for (device, settings) in wanted {
            // What the ports are called, read before anything is taken out of
            // `settings`: the rule moves onto the ear below, and a label is a
            // reading of the whole device.
            let name = port_name(&settings, device);

            // A device that is already listened to may still have moved: the
            // rule is what finds it in the graph, and editing one is how
            // somebody points the desk at a surface it could not name before.
            if let Some(ear) = self.ears.get_mut(&device) {
                ear.rule = settings.rule;

                // Motors switched off: the port goes, and with it the links, so
                // a desk that decided its surface fights the mix is not still
                // holding a wire into it.
                if !settings.feedback
                    && let Some(local) = ear.mouth.take()
                {
                    if node.ports.remove(Direction::Output, local) {
                        changed = true;
                    }

                    ear.mouth_links.clear();
                    mixer.remove_mouth(device);
                }

                if settings.feedback && ear.mouth.is_none() {
                    let local = mouth(node, rate, &name)?;

                    ear.mouth = Some(local);
                    changed = true;
                    mixer.attach_mouth(device, PortIndex::new(local.index() as u32));
                }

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
            //
            // **`MidiDevice::label` rather than the configured name alone.**
            // That argument was already written here and the code did not make
            // it: `settings.name` is `None` for every device added from the
            // settings page — the page draws what the *graph* calls it, so
            // storing a copy would be a second name to keep in step — and the
            // fallback was the raw identifier. So the one place a person reads a
            // port name showed `jSxCfswO-8Y` for a keyboard the desk could
            // perfectly well have called `Minilab3`.
            port.props.insert(prop::PORT_NAME, &name);
            port.props.insert(prop::PORT_ALIAS, &name);

            let local = port.id;
            changed = true;

            // The transport index is the local port's, exactly as it is for
            // every other port on this node; see `Bridge::transport_index`.
            mixer.attach_ear(device, PortIndex::new(local.index() as u32));

            let mouth = match settings.feedback {
                true => {
                    let local = mouth(node, rate, &name)?;
                    mixer.attach_mouth(device, PortIndex::new(local.index() as u32));
                    Some(local)
                }
                false => None,
            };

            self.ears.insert(
                device,
                EarPort {
                    local,
                    rule: settings.rule,
                    links: HashMap::new(),
                    mouth,
                    mouth_links: HashMap::new(),
                },
            );

            tracing::debug!(%device, ?local, "Listening to a control surface");
        }

        // A rule names the device, and an ear is what its links land on, so a
        // set that just moved is a set of links to ask for again.
        self.graph.dirty = true;

        Ok(changed)
    }
}

impl Bridge {
    /// Link each control surface to its ear, wherever the rule naming it
    /// currently points.
    ///
    /// **Livemix's own wiring, not a stored rule**, which is why this is here
    /// rather than in the desired set `GraphLinkReconciler` walks. Nobody drew
    /// this link in the patchbay: it follows from a device having been given the
    /// Surface role, and it is remade whenever the device comes back — which is
    /// the whole argument for a device being a [`api::Rule`] rather than a port
    /// name. The device reconciler beside it makes exactly the same case.
    ///
    /// Asked again whenever the graph moves rather than once when the ear is
    /// built, for the reason `reconcile_device_links` gives: a link names its
    /// ends by *global* id, and a global is something the registry answers with
    /// a moment later.
    pub(super) fn reconcile_ear_links(
        &mut self,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        let Some(our_node) = stream.node_global(node_id) else {
            return Ok(());
        };

        // What every ear should be connected to, resolved before anything is
        // created: the loop below hands the stream a mutable borrow, and the map
        // it was read from cannot be held across one.
        let mut make = Vec::new();
        let mut drop = Vec::new();

        // The mouth's, gathered on the same walk: it is the same rule pointed
        // the other way, and a second pass over the same map would be the same
        // work twice.
        let mut speak = Vec::new();
        let mut hush = Vec::new();

        for (&device, ear) in &self.ears {
            if let Some(local) = ear.mouth
                && let Some(own) = stream.own_port_global(node_id, Direction::Output, local)
            {
                // The far end is what the device *listens* on, which is an
                // input out there — the opposite side from the one the ear is
                // wired to, and the same rule names both.
                let matches = self.matching_ports(&ear.rule, api::Direction::Output);

                for (node, port) in &matches {
                    if !ear.mouth_links.contains_key(port) {
                        speak.push((device, *node, *port, own));
                    }
                }

                for &port in ear.mouth_links.keys() {
                    if !matches.iter().any(|&(_, matched)| matched == port) {
                        hush.push((device, port));
                    }
                }
            }

            let Some(own) = stream.own_port_global(node_id, Direction::Input, ear.local) else {
                // Not named by the registry yet. Left exactly as it is: reading
                // "not told yet" as "not there" would take the links down and
                // answer the question, and nothing would ask again.
                continue;
            };

            let matches = self.matching_ports(&ear.rule, api::Direction::Input);

            for (node, port) in &matches {
                if ear.links.contains_key(port) {
                    continue;
                }

                make.push((device, *node, *port, own));
            }

            // A surface that has been unplugged, or a rule that has been
            // narrowed until it no longer names what it did.
            for &port in ear.links.keys() {
                if !matches.iter().any(|&(_, matched)| matched == port) {
                    drop.push((device, port));
                }
            }
        }

        for (device, port) in drop {
            let Some(link) = self
                .ears
                .get_mut(&device)
                .and_then(|ear| ear.links.remove(&port))
            else {
                continue;
            };

            stream.destroy_graph_link(link)?;
            tracing::debug!(%device, ?port, "Unlinked a control surface");
        }

        for (device, port) in hush {
            let Some(link) = self
                .ears
                .get_mut(&device)
                .and_then(|ear| ear.mouth_links.remove(&port))
            else {
                continue;
            };

            stream.destroy_graph_link(link)?;
            tracing::debug!(%device, ?port, "Stopped telling a control surface");
        }

        // Out of livemix and into the device, which is the one line that differs
        // from the ear below: the ends are the same two ports read the other way
        // round.
        for (device, node, port, own) in speak {
            let link = stream.create_graph_link(our_node, own, node, port)?;

            if let Some(ear) = self.ears.get_mut(&device) {
                ear.mouth_links.insert(port, link);
            }

            tracing::debug!(%device, ?port, ?link, "Telling a control surface where it is");
        }

        for (device, node, port, own) in make {
            // Into livemix and never out of it: an ear listens. Sending to a
            // surface is a different feature with a different owner — see the
            // feedback item — and wiring it here would make every surface echo
            // whatever it sent the moment it was named.
            let link = stream.create_graph_link(node, port, our_node, own)?;

            if let Some(ear) = self.ears.get_mut(&device) {
                ear.links.insert(port, link);
            }

            tracing::debug!(%device, ?port, ?link, "Linked a control surface to its ear");
        }

        Ok(())
    }
}

/// What to call the desk's own ports for one control surface.
///
/// [`MidiDevice::label`] answers this everywhere else and answers it correctly:
/// what somebody called the device, else what its rule says it is, else the
/// identifier. The first two are what a patchbay wants. **The third is not a
/// name at all**, and a port is the one place it must never surface — the user
/// reported exactly that, a row reading `jSxCfswO-8Y` for a keyboard the desk
/// could perfectly well have called `Minilab3`.
///
/// # Why the last resort lives here and not in `label`
///
/// Because it is a fact about *ports*, not about devices. `label` has other
/// readers — the mapping list and the traffic monitor among them — and their
/// rows name a **device**, where "MIDI input" is simply the wrong noun. Moving
/// this inside `label` would fix the patchbay by making every other window say
/// something false, so the substitution belongs at the one call site that is
/// naming a port. Leave `label` alone.
///
/// # Why the identifier is kept rather than replaced
///
/// A bare literal would collide. Two devices that nothing can name would both
/// come out as "MIDI input", and a patchbay is precisely where a person wires
/// by name, so a collision there is unresolvable in a way an opaque name is
/// not. Keeping the identifier in parentheses buys the readable noun without
/// giving up uniqueness — and it is kept **whole** rather than shortened, since
/// a truncated identifier is only unique until two of them share a prefix,
/// which is the collision this exists to avoid.
///
/// # It is reached more often than it looks
///
/// `Rule::equals_of` matches exact equality only, so **every regex rule falls
/// through to it** — `node.name ~ "^Launchkey"` names a device perfectly well
/// to a human and yields nothing here. This is not the pathological case.
fn port_name(device: &MidiDevice, id: MidiDeviceId) -> String {
    let label = device.label(id);

    // Compared against the identifier rather than re-deriving what `label`
    // decided, because the alternative is a second copy of its three-answer
    // resolution here, free to drift from the one in `api`. A device deliberately
    // *named* the identifier is the only false positive, and it renders as the
    // same string either way.
    if label == id.to_string() {
        return format!("MIDI input ({id})");
    }

    label
}

/// Make the port livemix writes to one control surface on.
///
/// The ear's mirror, and deliberately the same three lines: the same format
/// parameters, because a device that speaks `application/control` speaks it in
/// both directions, and the same name, because the pair is one device and a
/// patchbay showing two differently-named rows for it would be asking somebody
/// to work out which is which.
fn mouth(node: &mut client::ClientNode, rate: u32, name: &str) -> Result<PortId> {
    let port = node.ports.insert(Direction::Output)?;
    port.props
        .insert(prop::FORMAT_DSP, format_dsp(Signal::Midi));
    add_port_params(port, rate, Signal::Midi)?;
    port.props.insert(prop::PORT_NAME, name);
    port.props.insert(prop::PORT_ALIAS, name);
    Ok(port.id)
}

#[cfg(test)]
mod tests {
    use api::{MidiDevice, MidiDeviceId, MidiRole, Rule};

    use super::port_name;

    /// **What the desk's own ports are called in a patchbay**, which is the one
    /// place a raw identifier must never reach: the user reported a row reading
    /// `jSxCfswO-8Y` for a keyboard that could have been called `Minilab3`.
    ///
    /// The last answer is the one this file adds, and it is deliberately not
    /// what [`MidiDevice::label`] does — see `port_name` for why the noun "MIDI
    /// input" belongs to a port rather than to a device, and why the identifier
    /// is kept whole beside it rather than dropped.
    #[test]
    fn a_port_is_named_for_its_device_and_never_for_its_identifier() {
        let id = MidiDeviceId::new(0x1f);

        let of = |rule: &str, name: Option<&str>| {
            port_name(
                &MidiDevice {
                    rule: Rule::parse(rule).unwrap(),
                    name: name.map(str::to_owned),
                    role: MidiRole::default(),
                    feedback: false,
                    advertise: false,
                    gone: false,
                },
                id,
            )
        };

        // What somebody called it, and what the rule says otherwise: both are
        // real names and both are passed straight through.
        assert_eq!(of("node.name = \"Midi-Bridge\"", Some("Keys")), "Keys");
        assert_eq!(of("node.name = \"Launchkey\"", None), "Launchkey");
        assert_eq!(
            of(
                "node.name = \"Midi-Bridge\" and port.alias = \"Minilab3:Minilab3 MIDI\"",
                None
            ),
            "Minilab3"
        );

        // **A regex rule names nothing exactly**, so it falls through — and this
        // is the ordinary case rather than the pathological one, because
        // `equals_of` matches equality only.
        assert_eq!(
            of("node.name ~ \"^Launchkey\"", None),
            format!("MIDI input ({id})")
        );

        // The identifier is still in there, whole: two unnameable devices are
        // two distinguishable rows, which a bare literal would not give.
        assert!(of("node.name ~ \"^Launchkey\"", None).contains(&id.to_string()));

        // And it is no longer a name on its own, which is what was reported.
        assert_ne!(of("node.name ~ \"^Launchkey\"", None), id.to_string());
    }
}
