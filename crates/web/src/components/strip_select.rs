//! **A track's strip target, as a portable answer list.** A track's feed
//! target used to be pickable only from the lane's own anchored, spatially
//! positioned menu (`Tracks::picker`, `Picking::Strip`/`Picking::Feed`) --
//! built from `Tracks`' own `NodeRef` anchors, which a page with no lane to
//! anchor against, such as a track's settings page, has none of. These
//! functions build the same grouped list of strips a [`Choice`] list, which
//! `Select` -- already portable, already used by Config for `TapSelect` --
//! can draw anywhere, no anchor of its own required. See 345c0a66.

use api::TrackTarget;
use yew::prelude::*;

use crate::Global;
use crate::components::{Choice, Swatch};
use crate::l10n::Phrases;

/// The strip a target names, or a placeholder if it no longer exists.
pub(crate) fn strip_name(global: &Global, l10n: &Phrases, target: TrackTarget) -> String {
    match target {
        TrackTarget::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| l10n.text("tracks-source-missing").to_string()),
        TrackTarget::Bus { id } => global
            .buses()
            .borrow()
            .get(&id)
            .map(|b| b.name.clone())
            .unwrap_or_else(|| l10n.text("tracks-source-missing").to_string()),
    }
}

/// That strip's colour as a dot, or nothing at all.
pub(crate) fn strip_swatch(global: &Global, l10n: &Phrases, target: Option<TrackTarget>) -> Html {
    let Some(target) = target else {
        return Html::default();
    };

    let style = match target {
        TrackTarget::Port { id } => global.ports().borrow().get(&id).map(|p| p.style),
        TrackTarget::Bus { id } => global.buses().borrow().get(&id).map(|b| b.style),
    }
    .unwrap_or_default();

    if style.color == api::Color::EMPTY {
        return Html::default();
    }

    html! { <Swatch color={style.color} label={strip_name(global, l10n, target)} /> }
}

/// **Every strip a feed could target**: whatever the lane already taps,
/// offered first and ungrouped, then every strip a lane could record from.
pub(crate) fn feed_choices(global: &Global, l10n: &Phrases) -> Vec<Choice<Option<TrackTarget>>> {
    let mut options = vec![Choice::new(None, l10n.text("tracks-feed-tap").to_string()).key("tap")];
    options.extend(source_choices(global, l10n));
    options
}

/// **Every strip a lane could record from**, grouped the way the lane's own
/// picker groups them: inputs, then outputs, then buses.
pub(crate) fn source_choices(global: &Global, l10n: &Phrases) -> Vec<Choice<Option<TrackTarget>>> {
    let mut options = Vec::new();

    let ports = global.ports().borrow();

    for (direction, heading) in [
        (api::Direction::Input, "tracks-source-inputs"),
        (api::Direction::Output, "tracks-source-outputs"),
    ] {
        for port in ports.values().filter(|p| p.direction == direction) {
            let target = TrackTarget::Port { id: port.id };

            options.push(
                Choice::new(Some(target), port.name.clone())
                    .glyph(strip_swatch(global, l10n, Some(target)))
                    .key(port.name.clone())
                    .group(l10n.text(heading).to_string()),
            );
        }
    }

    for bus in global.buses().borrow().values() {
        let target = TrackTarget::Bus { id: bus.id };

        options.push(
            Choice::new(Some(target), bus.name.clone())
                .glyph(strip_swatch(global, l10n, Some(target)))
                .key(bus.name.clone())
                .group(l10n.text("tracks-source-buses").to_string()),
        );
    }

    options
}

/// **Every channel the take player could point at**: outputs, then buses --
/// grouped the same way [`feed_choices`] groups its own port half. Inputs are
/// dropped, since nothing plays back through a capture endpoint, and there is
/// no tap option, since the take player always has a concrete destination
/// (unlike a feed, which can fall back to the strip it already taps).
pub(crate) fn player_choices(global: &Global, l10n: &Phrases) -> Vec<Choice<TrackTarget>> {
    let mut options = Vec::new();

    for port in global
        .ports()
        .borrow()
        .values()
        .filter(|p| p.direction == api::Direction::Output)
    {
        let target = TrackTarget::Port { id: port.id };

        options.push(
            Choice::new(target, port.name.clone())
                .glyph(strip_swatch(global, l10n, Some(target)))
                .key(port.name.clone())
                .group(l10n.text("tracks-source-outputs").to_string()),
        );
    }

    for bus in global.buses().borrow().values() {
        let target = TrackTarget::Bus { id: bus.id };

        options.push(
            Choice::new(target, bus.name.clone())
                .glyph(strip_swatch(global, l10n, Some(target)))
                .key(bus.name.clone())
                .group(l10n.text("tracks-source-buses").to_string()),
        );
    }

    options
}
