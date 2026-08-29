//! What this desk says about the devices out in the graph.
//!
//! A node is not livemix's: something else published it, and it comes and goes
//! as that thing is plugged in or started. What is held here is an *opinion*
//! about one — what to call it, and what colour to draw it — which is why it is
//! stored rather than asked of the graph. See [`api::Node`].
//!
//! **A device is coloured before anything is stored about it.** The colour comes
//! off the published name, so the row appears only when somebody says something
//! and what it starts out holding is exactly what was already on screen. Nothing
//! writes a row merely for having seen a device: a desk that did would accumulate
//! one for every application that has ever opened an audio stream.

use api::{Color, Node, NodeId, Style};

use crate::Global;

/// Every device anybody has said anything about, by identifier.
pub(crate) fn nodes(global: &Global) -> Vec<(NodeId, Node)> {
    global
        .configs()
        .borrow()
        .iter()
        .filter_map(|(key, value)| Some((Node::id_of(key)?, Node::decode(value)?)))
        .collect()
}

/// The row for one published name, if there is one.
///
/// **Matched on the name rather than found by key**, which is the whole shape of
/// this: the identifier is minted here and means nothing to the graph, so the
/// only thing a device arriving can be recognised by is what it publishes.
pub(crate) fn find(global: &Global, node: &str) -> Option<(NodeId, Node)> {
    nodes(global)
        .into_iter()
        .find(|(_, held)| held.node == node)
}

/// What one device is drawn in: what somebody chose, or the band its own name
/// seeds.
pub(crate) fn style(global: &Global, node: &str) -> Style {
    match find(global, node) {
        Some((_, held)) => held.style(),
        None => Node::seeded_style(node),
    }
}

/// What one device is called: what somebody called it, or what it calls itself.
pub(crate) fn label(global: &Global, node: &str, published: &str) -> String {
    match find(global, node) {
        Some((_, held)) => held.label(published).to_owned(),
        None => published.to_owned(),
    }
}

/// The identifier this device's settings are edited under, **minting the row if
/// it has none**.
///
/// Written out with the seeded colours rather than left empty, so what the row
/// says on the day it appears is what the matrix was already drawing. A row of
/// empty colours would read the same through [`api::Node::style`], but it would
/// then follow the seed if the seed ever changed, where somebody opening a
/// device's settings has been shown a colour and is entitled to keep it.
pub(crate) fn ensure(global: &Global, node: &str) -> NodeId {
    if let Some((id, _)) = find(global, node) {
        return id;
    }

    let id = NodeId::new(crate::ui::random_u64());
    let seeded = Node::seeded_style(node);

    let held = Node {
        node: node.to_owned(),
        name: None,
        color: seeded.color,
        text_color: seeded.text_color,
    };

    write(global, id, &held);
    id
}

/// One device's row by identifier, for a window that already holds one.
pub(crate) fn held(global: &Global, id: NodeId) -> Option<Node> {
    nodes(global)
        .into_iter()
        .find(|(held_id, _)| *held_id == id)
        .map(|(_, held)| held)
}

/// Change one thing about a device.
fn edit(global: &Global, id: NodeId, change: impl FnOnce(&mut Node) -> bool) -> bool {
    let Some(mut held) = held(global, id) else {
        return false;
    };

    if !change(&mut held) {
        return false;
    }

    write(global, id, &held);
    true
}

fn write(global: &Global, id: NodeId, held: &Node) {
    if let Some(payload) = held.encode() {
        global.set_config(Node::key(id), payload, Node::SCOPE);
    }
}

/// What to call this device instead of what it calls itself. An empty name is
/// stored as none, which is what hands the device back its published name rather
/// than leaving it answering to nothing.
pub(crate) fn set_name(global: &Global, id: NodeId, name: &str) -> bool {
    let name = name.trim();
    let next = (!name.is_empty()).then(|| name.to_owned());

    edit(global, id, |held| {
        if held.name == next {
            return false;
        }

        held.name = next;
        true
    })
}

pub(crate) fn set_color(global: &Global, id: NodeId, color: Color) -> bool {
    edit(global, id, |held| {
        if held.color == color {
            return false;
        }

        held.color = color;
        true
    })
}

pub(crate) fn set_text_color(global: &Global, id: NodeId, color: Color) -> bool {
    edit(global, id, |held| {
        if held.text_color == color {
            return false;
        }

        held.text_color = color;
        true
    })
}

/// Give a device back the colour its own name seeds, and the name it publishes.
///
/// The row stays: it is what the identifier is stable across, and a device that
/// has been reset once is likely to be tweaked again.
pub(crate) fn reset(global: &Global, id: NodeId) -> bool {
    edit(global, id, |held| {
        let seeded = Node::seeded_style(&held.node);

        let next = Node {
            node: held.node.clone(),
            name: None,
            color: seeded.color,
            text_color: seeded.text_color,
        };

        if *held == next {
            return false;
        }

        *held = next;
        true
    })
}
