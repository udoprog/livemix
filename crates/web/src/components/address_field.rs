//! Typing a control address, with the desk offering what it could be.

use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{ControlAddress, ControlAddressExt};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::{ContextMenu, MenuItem};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: AttrValue,
    pub(crate) onchange: Callback<String>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
    /// Presses joined after the field's own, such as copying the address.
    #[prop_or_default]
    pub(crate) children: Html,
}

/// How an address a person is typing reads against the desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    Empty,
    Unfinished,
    Real,
    Absent,
}

/// What the desk makes of some text in the field.
pub(crate) fn standing(global: &Global, l10n: &Phrases, text: &str) -> Standing {
    if text.trim().is_empty() {
        return Standing::Empty;
    }

    let Ok(address) = text.parse::<ControlAddress>() else {
        return Standing::Unfinished;
    };

    match address.read(global, l10n).is_some() {
        true => Standing::Real,
        false => Standing::Absent,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;

    use api::{Channel, Direction, Insertion, Kind, Polarity, PortId, Signal, Style};

    use super::{
        Standing, Step, controls, effect_controls, effects, resolve, shown, standing, step, strips,
    };
    use crate::Global;
    use crate::error::ErrorSink;
    use crate::state::{Fader, Port};

    /// A desk with one input port on it, which is enough to have a control that
    /// exists and a great many that do not.
    fn desk() -> Global {
        let global = Global::new(ErrorSink::new(yew::Callback::noop()));
        add_port(&global, 7, "Kick");
        global
    }

    /// Put one more input port on a desk.
    pub(crate) fn add_port(global: &Global, id: u64, name: &str) {
        let mut ports = global.ports().borrow_mut();

        let crate::state::Entry::Vacant(vacant) = ports.entry(PortId::new(id)) else {
            panic!("the desk already had this port");
        };

        vacant.insert(Port {
            direction: Direction::Input,
            id: PortId::new(id),
            order: 0,
            name: String::from(name),
            channel: Channel::default(),
            kind: Kind::Mono,
            midi_enabled: false,
            carries: api::Carries::of(Signal::Audio),
            style: Style::default(),
            controllers: Vec::new(),
            analyze: false,
            meter: Insertion::PostFaderEffects,
            trim: 1.0,
            output_gain: 1.0,
            output_delay: 0,
            report_latency: None,
            auto_output_delay: false,
            polarity: Polarity::default(),
            balance: 0.0,
            monitor: false,
            connected: true,
            disconnectable: false,
            record: false,
            desktop: false,
            device: false,
            app_hold: api::AppHold::Suggest,
            width: api::STRIP_UNITS,
            layout: None,
            fader: Fader::default(),
            outputs: HashMap::new(),
        });
    }

    /// The one control this desk has, spelled the way the desk spells it --
    /// which is base64, not the decimal a person types.
    fn gain() -> String {
        crate::components::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(7),
            },
            control: api::StripControl::Gain,
        }
        .to_string()
    }

    /// **Half an address is not a mistake.** The field is typed into, so it
    /// spends most of its life holding something unreadable; marking that would
    /// be marking the whole of every edit. What is worth marking is an address
    /// that reads perfectly and names nothing.
    #[test]
    fn only_an_address_that_names_nothing_is_marked() {
        let global = desk();
        let l10n = crate::l10n::phrases(crate::l10n::Locale::EN_US);

        assert_eq!(standing(&global, &l10n, ""), Standing::Empty);
        assert_eq!(standing(&global, &l10n, "   "), Standing::Empty);

        for half in ["i", "in", "in:", "in:7", "in:7/"] {
            assert_eq!(
                standing(&global, &l10n, half),
                Standing::Unfinished,
                "{half} was called a mistake while it was being typed"
            );
        }

        assert_eq!(standing(&global, &l10n, "in:7/gain"), Standing::Real);
        assert_eq!(standing(&global, &l10n, &gain()), Standing::Real);

        assert_eq!(standing(&global, &l10n, "in:99/gain"), Standing::Absent);
        assert_eq!(standing(&global, &l10n, "in:7/monitor"), Standing::Absent);
    }

    /// **What is offered is what the desk can actually move**, not every address
    /// that can be spelled. A monitor is an output's, so offering it on an input
    /// would be offering a mapping that never fires.
    #[test]
    fn nothing_is_offered_that_the_desk_would_not_move() {
        let global = desk();
        let l10n = crate::l10n::phrases(crate::l10n::Locale::EN_US);

        let strip = strips(&global, &l10n, "")
            .first()
            .map(|(strip, _)| *strip)
            .expect("the desk has a strip");

        let all = controls(&global, &l10n, strip)
            .into_iter()
            .map(|(address, _)| address.to_string())
            .collect::<Vec<_>>();

        assert!(all.contains(&gain()), "{all:?}");

        assert!(
            !all.iter().any(|a| a.ends_with("/monitor")),
            "a monitor was offered on an input: {all:?}"
        );

        for address in &all {
            assert!(
                address.parse::<crate::components::ControlAddress>().is_ok(),
                "{address} is offered and does not parse"
            );
        }
    }

    /// Typing narrows the list, which is the whole of what makes a menu usable
    /// on a desk with a hundred strips.
    #[test]
    fn what_is_typed_narrows_what_is_offered() {
        let global = desk();
        let l10n = crate::l10n::phrases(crate::l10n::Locale::EN_US);

        let by_name = strips(&global, &l10n, "kick");

        assert!(!by_name.is_empty(), "nothing matched a name that is there");

        assert!(
            by_name
                .iter()
                .all(|(strip, _)| strip.to_string().starts_with("in:")),
            "{by_name:?}"
        );

        assert_eq!(
            strips(&global, &l10n, "KICK").len(),
            by_name.len(),
            "matching is case-sensitive"
        );

        let printed = gain();
        let head = printed.split('/').next().expect("an address has a strip");

        assert!(
            strips(&global, &l10n, head)
                .iter()
                .any(|(strip, _)| strip.to_string() == head),
            "a pasted address does not narrow to itself"
        );

        assert!(strips(&global, &l10n, "nonesuch").is_empty());
    }

    /// **The picker knows which half of an address is done.** Until the strip is
    /// known there is nothing useful to say about the control, which is the
    /// whole of what makes this a picker rather than a list.
    #[test]
    fn the_step_is_whether_a_strip_has_been_named() {
        assert_eq!(step(""), None, "nothing typed names no strip");
        assert_eq!(step("in"), None, "half a strip is not one");
        assert_eq!(step("nonesuch/gain"), None, "a strip that does not parse");

        let printed = gain();
        let head = printed.split('/').next().expect("an address has a strip");

        assert_eq!(
            step(&printed).map(|s| s.to_string()),
            Some(head.to_owned()),
            "a whole address names its strip"
        );

        assert_eq!(
            step(&format!("{head}/")).map(|s| s.to_string()),
            Some(head.to_owned()),
            "a strip and the separator is what a pick writes"
        );
    }

    /// **The field shows names and keeps the address underneath**: what is
    /// shown reads back as the same address, a name typed in any case finds
    /// its strip, and an address typed as one is left alone.
    #[test]
    fn a_strip_is_shown_by_name_and_typed_by_name() {
        let global = desk();
        let l10n = crate::l10n::phrases(crate::l10n::Locale::EN_US);
        let gain = gain();
        let head = gain.split('/').next().expect("an address has a strip");

        assert_eq!(shown(&global, &l10n, &gain), "Kick / Fader");
        assert_eq!(shown(&global, &l10n, &format!("{head}/")), "Kick / ");
        assert_eq!(resolve(&global, &l10n, "Kick / Fader"), gain);
        assert_eq!(resolve(&global, &l10n, "kick/gain"), gain);
        assert_eq!(resolve(&global, &l10n, "Kick / "), format!("{head}/"));
        assert_eq!(resolve(&global, &l10n, "Kick / Fa"), format!("{head}/Fa"));
        assert_eq!(shown(&global, &l10n, &format!("{head}/Fa")), "Kick / Fa");
        assert_eq!(resolve(&global, &l10n, "in:7/gain"), "in:7/gain");
        assert_eq!(resolve(&global, &l10n, "Kic"), "Kic");
        assert_eq!(shown(&global, &l10n, "Kic"), "Kic");
        assert_eq!(
            shown(&global, &l10n, "global/midi-panic"),
            "global/midi-panic"
        );
        assert_eq!(shown(&global, &l10n, "in:99/gain"), "in:99/gain");

        for address in controls(
            &global,
            &l10n,
            step(&gain)
                .and_then(|s| match s {
                    Step::Strip(strip) => Some(strip),
                    Step::Effect(..) => None,
                })
                .expect("a strip"),
        )
        .into_iter()
        .map(|(address, _)| address.to_string())
        {
            assert_eq!(
                resolve(&global, &l10n, &shown(&global, &l10n, &address)),
                address,
                "{address} does not come back from how it is shown"
            );
        }
    }

    /// **Two strips of one name are told apart by their address**, shown in
    /// brackets after the name; the bare name then names neither.
    #[test]
    fn two_strips_of_one_name_show_their_address() {
        let global = desk();
        add_port(&global, 8, "Kick");
        let l10n = crate::l10n::phrases(crate::l10n::Locale::EN_US);

        let head = |id| {
            api::ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(id),
            }
            .to_string()
        };

        for id in [7, 8] {
            let address = format!("{}/mute", head(id));
            let seen = shown(&global, &l10n, &address);

            assert_eq!(seen, format!("Kick ({}) / Mute", head(id)));
            assert_eq!(resolve(&global, &l10n, &seen), address);
        }

        assert_eq!(resolve(&global, &l10n, "Kick / Mute"), "Kick / Mute");
    }

    /// A desk whose one strip carries an equalizer, named by the person.
    fn desk_with_effect() -> (Global, api::ChainHost, api::PluginId) {
        let global = desk();
        let host = api::ChainHost::Port { id: PortId::new(7) };
        let id = api::PluginId::new(3);

        global.plugins().borrow_mut().update(
            host,
            crate::state::Plugin {
                id,
                kind: api::PluginKind::Eq,
                name: String::from("Kick shape"),
                insertion: Insertion::PostFader,
                order: 0,
                enabled: true,
                width: api::PluginWidth::FOLLOW,
                settings: Default::default(),
                keys: Vec::new(),
                ports: api::ChainPorts::DEFAULT,
                taps: Vec::new(),
            },
        );

        (global, host, id)
    }

    /// **A strip's effects are offered by the name its editor shows**, and
    /// picking one leads to its switch and every parameter, each an address
    /// that reads back as something the desk moves.
    #[test]
    fn a_strip_offers_its_effects_and_an_effect_its_parameters() {
        let (global, host, id) = desk_with_effect();
        let l10n = crate::l10n::phrases(crate::l10n::Locale::EN_US);

        let strip = api::ControlStrip::Port {
            direction: Direction::Input,
            port: PortId::new(7),
        };

        let offered = effects(&global, &l10n, strip);
        assert_eq!(offered.len(), 1);
        assert_eq!((offered[0].0, offered[0].1), (host, id));
        assert_eq!(offered[0].2.as_str(), "Kick shape");

        let head = crate::components::ControlAddress::effect_head(host, id);
        assert_eq!(step(&format!("{head}/")), Some(Step::Effect(host, id)));
        assert_eq!(
            step(&format!("{head}/")).map(|s| s.to_string()),
            Some(head.clone())
        );

        let all = effect_controls(&global, &l10n, host, id)
            .into_iter()
            .map(|address| address.to_string())
            .collect::<Vec<_>>();

        assert!(all[0].ends_with("/enabled"), "{all:?}");
        assert!(
            all.contains(&format!("{head}/highpass.freq")),
            "a parameter was not offered: {all:?}"
        );

        for address in &all {
            assert_eq!(
                standing(&global, &l10n, address),
                Standing::Real,
                "{address} is offered and names nothing"
            );
        }

        let dca = api::ControlStrip::Dca {
            dca: api::DcaId::new(1),
        };
        assert!(effects(&global, &l10n, dca).is_empty());

        let freq_text = format!("{head}/highpass.freq");
        assert_eq!(
            shown(&global, &l10n, &freq_text),
            "Kick / Kick shape / Highpass freq"
        );
        assert_eq!(
            resolve(&global, &l10n, "kick / kick shape / highpass freq"),
            freq_text
        );
        assert_eq!(
            resolve(&global, &l10n, "Kick / Kick shape / "),
            format!("{head}/")
        );

        let freq = crate::components::ControlAddress::Param {
            host,
            plugin: id,
            key: "highpass.freq".parse().expect("a parameter key"),
        };
        let look = crate::components::ControlAddressExt::read(freq, &global, &l10n)
            .expect("the parameter reads");
        let name =
            crate::components::midi_mapping_config::control_name(&global, freq, &look, &l10n);

        assert!(
            name.contains("Highpass freq") && name.contains("Kick shape"),
            "a mapping to a parameter reads as {name:?}"
        );
    }
}

/// **One strip the desk holds, and what it is called.**
pub(crate) fn strips(
    global: &Global,
    l10n: &Phrases,
    typed: &str,
) -> Vec<(api::ControlStrip, String)> {
    let mut out = Vec::new();

    {
        let ports = global.ports().borrow();

        for port in ports.values() {
            let strip = api::ControlStrip::Port {
                direction: port.direction,
                port: port.id,
            };

            out.push((strip, port.name.clone()));
        }
    }

    {
        let buses = global.buses().borrow();

        for bus in buses.values() {
            out.push((api::ControlStrip::Bus { bus: bus.id }, bus.name.clone()));
        }
    }

    {
        let dcas = global.dcas().borrow();

        for dca in dcas.values() {
            out.push((api::ControlStrip::Dca { dca: dca.id }, dca.name.clone()));
        }
    }

    for (strip, name) in &mut out {
        if name.trim().is_empty() {
            *name = strip.to_string();
        }
    }

    let _ = l10n;

    let typed = typed
        .trim()
        .split('/')
        .next()
        .unwrap_or_default()
        .to_lowercase();

    if !typed.is_empty() {
        out.retain(|(strip, name)| {
            name.to_lowercase().contains(&typed)
                || strip.to_string().to_lowercase().contains(&typed)
        });
    }

    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

/// **The desk's own controls**, which stand on no strip and so have no first
/// step to choose: the whole address is one press.
pub(crate) fn globals(global: &Global, l10n: &Phrases, typed: &str) -> Vec<ControlAddress> {
    let typed = typed.trim().to_lowercase();
    let tail = typed.rsplit('/').next().unwrap_or_default();

    api::GlobalControl::ALL
        .into_iter()
        .map(|control| ControlAddress::Global { control })
        .filter(|address| {
            let Some(look) = address.read(global, l10n) else {
                return false;
            };

            typed.is_empty()
                || address.to_string().to_lowercase().contains(&typed)
                || crate::components::named(*address, &look, l10n)
                    .name
                    .to_lowercase()
                    .contains(tail)
        })
        .collect()
}

/// **What one strip actually carries.**
pub(crate) fn controls(
    global: &Global,
    l10n: &Phrases,
    strip: api::ControlStrip,
) -> Vec<(ControlAddress, api::StripControl)> {
    api::StripControl::ALL
        .into_iter()
        .map(|control| (ControlAddress::Strip { strip, control }, control))
        .filter(|(address, _)| address.read(global, l10n).is_some())
        .collect()
}

/// Where a strip stands among the offers, what that group is called, and the
/// colours it wears.
pub(crate) fn strip_look(
    global: &Global,
    l10n: &Phrases,
    strip: api::ControlStrip,
) -> (u8, AttrValue, api::Style) {
    match strip {
        api::ControlStrip::Port { direction, port } => {
            let style = global
                .ports()
                .borrow()
                .get(&port)
                .map(|port| port.style)
                .unwrap_or_default();

            match direction {
                api::Direction::Input => (0, l10n.text("mix-group-inputs").into(), style),
                api::Direction::Output => (1, l10n.text("mix-group-outputs").into(), style),
            }
        }
        api::ControlStrip::Bus { bus } | api::ControlStrip::Send { bus, .. } => {
            let style = global
                .buses()
                .borrow()
                .get(&bus)
                .map(|bus| bus.style)
                .unwrap_or_default();
            (2, l10n.text("mix-group-buses").into(), style)
        }
        api::ControlStrip::Dca { dca } => {
            let style = global
                .dcas()
                .borrow()
                .get(&dca)
                .map(|dca| dca.style)
                .unwrap_or_default();
            (3, l10n.text("mix-group-dcas").into(), style)
        }
    }
}

/// **What the part of an address before its `/` has settled**, so the picker
/// knows what to offer next: a strip's controls and effects, or one effect's
/// switch and parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Strip(api::ControlStrip),
    Effect(api::ChainHost, api::PluginId),
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Step::Strip(strip) => strip.fmt(f),
            Step::Effect(host, plugin) => f.write_str(&ControlAddress::effect_head(host, plugin)),
        }
    }
}

/// **Which half of an address has been typed**, so the picker knows what to
/// offer next.
pub(crate) fn step(text: &str) -> Option<Step> {
    let (head, _) = text.trim().split_once('/')?;

    if head.starts_with("fx:") {
        let (host, plugin) = ControlAddress::parse_effect_head(head).ok()?;
        return Some(Step::Effect(host, plugin));
    }

    head.parse().ok().map(Step::Strip)
}

/// The chain a strip carries its effects in, where it carries any.
fn chain_of(strip: api::ControlStrip) -> Option<api::ChainHost> {
    match strip {
        api::ControlStrip::Port { direction: _, port } => Some(api::ChainHost::Port { id: port }),
        api::ControlStrip::Bus { bus } => Some(api::ChainHost::Bus { id: bus }),
        api::ControlStrip::Send { .. } | api::ControlStrip::Dca { .. } => None,
    }
}

/// **The effects on one strip, in chain order**, each called what its editor
/// calls it.
pub(crate) fn effects(
    global: &Global,
    l10n: &Phrases,
    strip: api::ControlStrip,
) -> Vec<(api::ChainHost, api::PluginId, AttrValue)> {
    let Some(host) = chain_of(strip) else {
        return Vec::new();
    };

    global
        .plugins()
        .borrow()
        .chain(host)
        .iter()
        .map(|plugin| (host, plugin.id, plugin.title(l10n)))
        .collect()
}

/// **What one effect offers to be moved**: its switch, then each of its
/// parameters in the order its editor lists them.
pub(crate) fn effect_controls(
    global: &Global,
    l10n: &Phrases,
    host: api::ChainHost,
    plugin: api::PluginId,
) -> Vec<ControlAddress> {
    let params = {
        let plugins = global.plugins().borrow();

        let Some(held) = plugins.chain(host).iter().find(|p| p.id == plugin) else {
            return Vec::new();
        };

        held.params()
    };

    let enabled = ControlAddress::Plugin {
        host,
        plugin,
        control: api::PluginControl::Enabled,
    };

    std::iter::once(enabled)
        .chain(params.iter().filter_map(|param| {
            Some(ControlAddress::Param {
                host,
                plugin,
                key: param.key.parse().ok()?,
            })
        }))
        .filter(|address| address.read(global, l10n).is_some())
        .collect()
}

/// **What a control is called in the field**, without the strip or effect it
/// is on, since the field names those itself.
pub(crate) fn short_name(
    global: &Global,
    l10n: &Phrases,
    address: ControlAddress,
) -> Option<AttrValue> {
    let look = address.read(global, l10n)?;
    let named = crate::components::named(address, &look, l10n);

    Some(match address {
        ControlAddress::Strip { .. } | ControlAddress::Global { .. } => named.name,
        _ => named.caption.unwrap_or(named.name),
    })
}

/// A name as the field shows it: bare where it is the only one of its kind,
/// and followed by its address in brackets where another shares it.
fn distinct(name: &str, shared: bool, raw: &str) -> String {
    match shared {
        true => format!("{name} ({raw})"),
        false => name.to_owned(),
    }
}

/// Whether some shown or typed text names the thing called `name` at `raw`.
fn names(typed: &str, name: &str, raw: &str) -> bool {
    let typed = typed.trim();

    typed.eq_ignore_ascii_case(raw)
        || typed.to_lowercase() == name.to_lowercase()
        || typed.to_lowercase() == format!("{name} ({raw})").to_lowercase()
}

/// The one of `all` that `typed` names. A name two of them share names
/// neither, unless it carries the address that tells them apart.
fn find<T: Copy>(all: &[(T, String, String)], typed: &str) -> Option<T> {
    let raw = all
        .iter()
        .find(|(_, _, raw)| typed.trim().eq_ignore_ascii_case(raw));

    if let Some((found, _, _)) = raw {
        return Some(*found);
    }

    let mut hits = all.iter().filter(|(_, name, raw)| names(typed, name, raw));
    let (found, _, _) = hits.next()?;

    match hits.next() {
        Some(_) => None,
        None => Some(*found),
    }
}

/// Every strip with its name and the address the name stands for.
fn named_strips(global: &Global, l10n: &Phrases) -> Vec<(api::ControlStrip, String, String)> {
    strips(global, l10n, "")
        .into_iter()
        .map(|(strip, name)| (strip, name, strip.to_string()))
        .collect()
}

/// Every effect on a strip with its name and the head it stands for.
fn named_effects(
    global: &Global,
    l10n: &Phrases,
    strip: api::ControlStrip,
) -> Vec<((api::ChainHost, api::PluginId), String, String)> {
    effects(global, l10n, strip)
        .into_iter()
        .map(|(host, plugin, name)| {
            (
                (host, plugin),
                name.to_string(),
                ControlAddress::effect_head(host, plugin),
            )
        })
        .collect()
}

/// How one of a list reads in the field.
fn shown_in<T: PartialEq>(all: &[(T, String, String)], which: &T) -> Option<String> {
    let (_, name, raw) = all.iter().find(|(held, _, _)| held == which)?;
    let shared = all
        .iter()
        .filter(|(_, other, _)| other.to_lowercase() == name.to_lowercase())
        .count()
        > 1;

    Some(distinct(name, shared, raw))
}

/// The strip a chain is on.
fn strip_of(global: &Global, host: api::ChainHost) -> Option<api::ControlStrip> {
    Some(match host {
        api::ChainHost::Port { id } => api::ControlStrip::Port {
            direction: global.ports().borrow().get(&id)?.direction,
            port: id,
        },
        api::ChainHost::Bus { id } => api::ControlStrip::Bus { bus: id },
    })
}

/// **An address as a person reads it**: the strip's name, then the effect's
/// where there is one, then the control's, as in `Kick / Mute`. Whatever part
/// names nothing on this desk is left as it was written, so text that is not
/// an address, or not yet one, comes back unchanged.
pub(crate) fn shown(global: &Global, l10n: &Phrases, text: &str) -> String {
    let Some((head, tail)) = text.split_once('/') else {
        return text.to_owned();
    };

    let all = named_strips(global, l10n);

    if let Ok(strip) = head.parse::<api::ControlStrip>() {
        let Some(strip_name) = shown_in(&all, &strip) else {
            return text.to_owned();
        };

        let control = controls(global, l10n, strip)
            .into_iter()
            .find(|(address, _)| address.to_string() == text)
            .and_then(|(address, _)| short_name(global, l10n, address))
            .map_or_else(|| tail.to_owned(), |name| name.to_string());

        return format!("{strip_name} / {control}");
    }

    let effect = match head.strip_prefix("fxs:") {
        Some(rest) => ControlAddress::parse_effect_head(&format!("fx:{rest}")),
        None => ControlAddress::parse_effect_head(head),
    };

    let Ok((host, plugin)) = effect else {
        return text.to_owned();
    };

    let Some(strip) = strip_of(global, host) else {
        return text.to_owned();
    };

    let (Some(strip_name), Some(effect_name)) = (
        shown_in(&all, &strip),
        shown_in(&named_effects(global, l10n, strip), &(host, plugin)),
    ) else {
        return text.to_owned();
    };

    let control = effect_controls(global, l10n, host, plugin)
        .into_iter()
        .find(|address| address.to_string() == text)
        .and_then(|address| short_name(global, l10n, address))
        .map_or_else(|| tail.to_owned(), |name| name.to_string());

    format!("{strip_name} / {effect_name} / {control}")
}

/// **What someone typed, as the address it means.** The inverse of [`shown`]:
/// names are looked up, in any case, and an address typed as one is kept as
/// it is. As much as can be resolved is, so a half-typed control on a named
/// strip still offers that strip's controls.
pub(crate) fn resolve(global: &Global, l10n: &Phrases, typed: &str) -> String {
    let text = typed.trim();

    if text.parse::<ControlAddress>().is_ok() || step(text).is_some() {
        return typed.to_owned();
    }

    let Some((head, rest)) = text.split_once('/') else {
        return typed.to_owned();
    };

    let Some(strip) = find(&named_strips(global, l10n), head) else {
        return typed.to_owned();
    };

    if let Some((effect, tail)) = rest.split_once('/')
        && let Some((host, plugin)) = find(&named_effects(global, l10n, strip), effect)
    {
        let head = ControlAddress::effect_head(host, plugin);
        let tail = tail.trim();

        if tail.is_empty() {
            return format!("{head}/");
        }

        let hit = effect_controls(global, l10n, host, plugin)
            .into_iter()
            .find(|address| {
                short_name(global, l10n, *address).is_some_and(|name| names(tail, &name, ""))
                    || address.to_string().rsplit('/').next() == Some(tail)
            });

        return match hit {
            Some(address) => address.to_string(),
            None => format!("{head}/{tail}"),
        };
    }

    let tail = rest.trim();

    if tail.is_empty() {
        return format!("{strip}/");
    }

    let hit = controls(global, l10n, strip)
        .into_iter()
        .find(|(address, control)| {
            short_name(global, l10n, *address).is_some_and(|name| names(tail, &name, ""))
                || control.to_string().eq_ignore_ascii_case(tail)
        });

    match hit {
        Some((address, _)) => address.to_string(),
        None => format!("{strip}/{tail}"),
    }
}

/// The colours of the strip an effect stands on.
fn host_style(global: &Global, host: api::ChainHost) -> api::Style {
    match host {
        api::ChainHost::Port { id } => global.ports().borrow().get(&id).map(|port| port.style),
        api::ChainHost::Bus { id } => global.buses().borrow().get(&id).map(|bus| bus.style),
    }
    .unwrap_or_default()
}

/// A field for typing a control address, which offers what it could be and says
/// when it is not one.
#[function_component]
pub(crate) fn AddressField(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();

    let text = props.value.to_string();
    let standing = standing(&global, &l10n, &text);

    let typed = use_state_eq(|| None::<(String, String)>);

    let oninput = {
        let typed = typed.clone();
        let global = global.clone();
        let l10n = l10n.clone();

        use_callback(props.onchange.clone(), move |e: InputEvent, onchange| {
            let input: HtmlInputElement = e.target_unchecked_into();
            let text = input.value();
            let address = resolve(&global, &l10n, &text);
            typed.set(Some((text, address.clone())));
            onchange.emit(address);
        })
    };

    let showing = match &*typed {
        Some((text, address)) if *address == props.value.as_str() => text.clone(),
        _ => shown(&global, &l10n, &text),
    };

    let open = use_state(|| false);
    let chosen = step(&text);

    let toggle = {
        let open = open.clone();
        use_callback(*open, move |_: MouseEvent, now| open.set(!*now))
    };

    let close = {
        let open = open.clone();
        use_callback((), move |(), ()| open.set(false))
    };

    let pick_strip = use_callback(
        props.onchange.clone(),
        move |strip: api::ControlStrip, onchange| {
            onchange.emit(format!("{strip}/"));
        },
    );

    let pick_effect = use_callback(
        props.onchange.clone(),
        move |(host, plugin): (api::ChainHost, api::PluginId), onchange| {
            onchange.emit(format!("{}/", ControlAddress::effect_head(host, plugin)));
        },
    );

    let pick_control = {
        let open = open.clone();

        use_callback(
            props.onchange.clone(),
            move |address: ControlAddress, onchange| {
                onchange.emit(address.to_string());
                open.set(false);
            },
        )
    };

    let needle = match standing {
        Standing::Real | Standing::Absent => String::new(),
        _ => text.clone(),
    };

    let tail = text
        .trim()
        .split_once('/')
        .map(|(_, tail)| tail.to_lowercase())
        .unwrap_or_default();

    let offers: Vec<Offer> = match chosen {
        Some(Step::Effect(host, plugin)) => {
            let style = host_style(&global, host);

            effect_controls(&global, &l10n, host, plugin)
                .into_iter()
                .map(|address| {
                    let label = address
                        .read(&global, &l10n)
                        .map(|look| {
                            let named = crate::components::named(address, &look, &l10n);
                            named.caption.unwrap_or(named.name)
                        })
                        .unwrap_or_else(|| AttrValue::from(address.to_string()));

                    let pick = pick_control.clone();

                    Offer {
                        label,
                        path: address.to_string(),
                        pick: Callback::from(move |()| pick.emit(address)),
                        group: None,
                        style,
                    }
                })
                .filter(|offer| {
                    tail.is_empty()
                        || offer.path.to_lowercase().contains(&format!("/{tail}"))
                        || offer.label.to_lowercase().contains(&tail)
                })
                .collect()
        }
        Some(Step::Strip(strip)) => {
            let style = strip_look(&global, &l10n, strip).2;
            let group = l10n.text("address-group-effects");

            let effects = effects(&global, &l10n, strip)
                .into_iter()
                .map(|(host, plugin, name)| {
                    let pick = pick_effect.clone();

                    Offer {
                        label: name,
                        path: format!("{}/", ControlAddress::effect_head(host, plugin)),
                        pick: Callback::from(move |()| pick.emit((host, plugin))),
                        group: Some(group.clone().into()),
                        style,
                    }
                })
                .filter(|offer| tail.is_empty() || offer.label.to_lowercase().contains(&tail))
                .collect::<Vec<_>>();

            controls(&global, &l10n, strip)
                .into_iter()
                .map(|(address, control)| {
                    let label = address
                        .read(&global, &l10n)
                        .map(|look| crate::components::named(address, &look, &l10n).name)
                        .unwrap_or_else(|| AttrValue::from(control.to_string()));

                    let pick = pick_control.clone();

                    Offer {
                        label,
                        path: address.to_string(),
                        pick: Callback::from(move |()| pick.emit(address)),
                        group: None,
                        style,
                    }
                })
                .filter(|offer| {
                    tail.is_empty()
                        || offer.path.to_lowercase().contains(&format!("/{tail}"))
                        || offer.label.to_lowercase().contains(&tail)
                })
                .chain(effects)
                .collect()
        }
        None => {
            let mut strips = strips(&global, &l10n, &needle)
                .into_iter()
                .map(|(strip, name)| {
                    let pick = pick_strip.clone();
                    let (order, group, style) = strip_look(&global, &l10n, strip);

                    (
                        order,
                        Offer {
                            label: AttrValue::from(name),
                            path: format!("{strip}/"),
                            pick: Callback::from(move |()| pick.emit(strip)),
                            group: Some(group),
                            style,
                        },
                    )
                })
                .collect::<Vec<_>>();

            strips.sort_by_key(|(order, _)| *order);
            let strips = strips.into_iter().map(|(_, offer)| offer);
            let desk = l10n.text("address-group-desk");

            let globals = globals(&global, &l10n, &needle).into_iter().map(|address| {
                let label = address
                    .read(&global, &l10n)
                    .map(|look| crate::components::named(address, &look, &l10n).name)
                    .unwrap_or_else(|| AttrValue::from(address.to_string()));

                let pick = pick_control.clone();

                Offer {
                    label,
                    path: address.to_string(),
                    pick: Callback::from(move |()| pick.emit(address)),
                    group: Some(desk.clone().into()),
                    style: api::Style::EMPTY,
                }
            });

            strips.chain(globals).collect()
        }
    };

    let rows = offers
        .iter()
        .map(|offer| {
            let pick = offer.pick.clone();

            html! {
                <MenuItem
                    test="address-offer"
                    address={offer.path.clone()}
                    onclick={Callback::from(move |_: MouseEvent| pick.emit(()))}
                >
                    {offer.label.clone()}
                </MenuItem>
            }
        })
        .collect::<Html>();

    let suggesting = use_state_eq(|| false);
    let highlight = use_state_eq(|| 0usize);
    let lit = (*highlight).min(offers.len().saturating_sub(1));

    let onfocus = {
        let suggesting = suggesting.clone();
        Callback::from(move |_: FocusEvent| suggesting.set(true))
    };

    let onblur = {
        let suggesting = suggesting.clone();
        let typed = typed.clone();

        Callback::from(move |_: FocusEvent| {
            suggesting.set(false);
            typed.set(None);
        })
    };

    let oninput = {
        let suggesting = suggesting.clone();
        let highlight = highlight.clone();
        let oninput = oninput.clone();

        Callback::from(move |e: InputEvent| {
            suggesting.set(true);
            highlight.set(0);
            oninput.emit(e);
        })
    };

    let onkeydown = {
        let suggesting = suggesting.clone();
        let highlight = highlight.clone();
        let picks = offers
            .iter()
            .map(|offer| offer.pick.clone())
            .collect::<Vec<_>>();
        let shown = *suggesting;

        Callback::from(move |e: KeyboardEvent| {
            if !shown || picks.is_empty() {
                return;
            }

            match e.key().as_str() {
                "ArrowDown" => {
                    e.prevent_default();
                    highlight.set((lit + 1).min(picks.len() - 1));
                }
                "ArrowUp" => {
                    e.prevent_default();
                    highlight.set(lit.saturating_sub(1));
                }
                "Enter" | "Tab" => {
                    if let Some(pick) = picks.get(lit) {
                        e.prevent_default();
                        highlight.set(0);
                        pick.emit(());
                    }
                }
                "Escape" => {
                    e.prevent_default();
                    e.stop_propagation();
                    suggesting.set(false);
                }
                _ => {}
            }
        })
    };

    let shown = *suggesting && !*open && !offers.is_empty() && standing != Standing::Real;

    let suggestions = shown.then(|| {
        html! {
            <div
                key="suggest"
                class={class::ADDRESS_SUGGEST}
                data-test="address-suggest"
                role="listbox"
                onmousedown={Callback::from(|e: MouseEvent| e.prevent_default())}
            >
                {for offers.iter().enumerate().map(|(index, offer)| {
                    let pick = offer.pick.clone();
                    let heading = offer
                        .group
                        .clone()
                        .filter(|group| index == 0 || offers[index - 1].group.as_ref() != Some(group));
                    let coloured = offer.style.color != api::Color::EMPTY;

                    html! {
                        <>
                        if let Some(group) = heading {
                            <span class={class::ADDRESS_SUGGEST_GROUP}>{group}</span>
                        }
                        <button
                            style={coloured.then(|| offer.style.port_style().to_string())}
                            type="button"
                            class={classes!(
                                class::ADDRESS_SUGGEST_ROW,
                                coloured.then_some(class::COLOURED),
                                (index == lit).then_some(class::ACTIVE),
                            )}
                            data-test="address-suggestion"
                            data-address={offer.path.clone()}
                            onclick={Callback::from(move |_: MouseEvent| pick.emit(()))}
                        >
                            <span class={class::ADDRESS_SUGGEST_NAME}>{offer.label.clone()}</span>
                            <span class={class::ADDRESS_SUGGEST_PATH}>{offer.path.clone()}</span>
                        </button>
                        </>
                    }
                })}
            </div>
        }
    });

    let anchor = use_node_ref();

    html! {
        <span class={classes!(class::ADDRESS_FIELD, props.class.clone())}>
        <span key="row" class={classes!(class::JOINED, class::ADDRESS_FIELD_ROW)}>
            <input
                type="text"
                class={classes!(
                    class::INPUT_TEXT,
                    class::FILL,
                    matches!(standing, Standing::Absent).then_some(class::MISTAKE),
                )}
                value={showing}
                disabled={props.disabled}
                data-address={props.value.clone()}
                data-test={props.test.clone()}
                data-standing={match standing {
                    Standing::Empty => "empty",
                    Standing::Unfinished => "unfinished",
                    Standing::Real => "real",
                    Standing::Absent => "absent",
                }}
                title={l10n.text("address-field-hint")}
                autocomplete="off"
                {oninput}
                {onfocus}
                {onblur}
                {onkeydown}
            />

            <button
                ref={anchor.clone()}
                type="button"
                class={plinth::class::BUTTON}
                data-test="address-field-open"
                disabled={props.disabled}
                title={l10n.text("address-field-pick")}
                onclick={toggle}
            >
                <icon name="cursor-arrow-rays" />
                <span>{l10n.text("address-field-pick-label")}</span>
            </button>

            {props.children.clone()}
        </span>

            {for suggestions}

            {for open.then(|| html! {
                <ContextMenu
                    key="menu"
                    icon="cursor-arrow-rays"
                    prompt={l10n.text(match chosen {
                        Some(_) => "address-field-control",
                        None => "address-field-strip",
                    })}
                    anchor={anchor.clone()}
                    on_close={close}
                >
                    {rows}
                </ContextMenu>
            })}
        </span>
    }
}

/// One thing the field offers for what has been typed: a strip to go on from,
/// or a whole address.
struct Offer {
    label: AttrValue,
    path: String,
    pick: Callback<()>,
    group: Option<AttrValue>,
    style: api::Style,
}
