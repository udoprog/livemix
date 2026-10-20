//! Every control the desk has, under the thing it belongs to.

use api::{ControlStrip, Direction, TrackControl};
use yew::prelude::*;

use crate::Global;
use crate::components::address_field::{
    controls, effect_controls, effects, globals, short_name, strip_look, strips,
};
use crate::components::{Choice, ControlAddress, ControlAddressExt, Select, Swatch, TextInput};
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::state::{Change, Listener};

/// Which kind of thing the list is narrowed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    All,
    Inputs,
    Outputs,
    Buses,
    Dcas,
    Tracks,
    Desk,
}

impl Family {
    /// In the order the picker offers them, which is the order the list draws
    /// its groups in.
    const ALL: [Family; 7] = [
        Family::All,
        Family::Inputs,
        Family::Outputs,
        Family::Buses,
        Family::Dcas,
        Family::Tracks,
        Family::Desk,
    ];

    /// What a test picks this family by.
    fn slug(self) -> &'static str {
        match self {
            Family::All => "all",
            Family::Inputs => "inputs",
            Family::Outputs => "outputs",
            Family::Buses => "buses",
            Family::Dcas => "dcas",
            Family::Tracks => "tracks",
            Family::Desk => "desk",
        }
    }

    /// The message this family is named by.
    fn label(self) -> &'static str {
        match self {
            Family::All => "controls-family-all",
            Family::Inputs => "mix-group-inputs",
            Family::Outputs => "mix-group-outputs",
            Family::Buses => "mix-group-buses",
            Family::Dcas => "mix-group-dcas",
            Family::Tracks => "window-tracks",
            Family::Desk => "controls-family-desk",
        }
    }
}

/// One control as the list draws it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) address: ControlAddress,
    pub(crate) name: AttrValue,
    pub(crate) value: String,
}

impl Row {
    fn matches(&self, needle: &str) -> bool {
        self.name.to_lowercase().contains(needle)
            || self.address.to_string().to_lowercase().contains(needle)
    }
}

/// One effect on a strip, and its controls.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Effect {
    pub(crate) name: AttrValue,
    pub(crate) rows: Vec<Row>,
}

impl Effect {
    /// What of this effect is left once narrowed to `needle`: all of it where
    /// its name matches, otherwise only the controls that do.
    fn narrowed(&self, needle: &str) -> Option<Self> {
        if self.name.to_lowercase().contains(needle) {
            return Some(self.clone());
        }

        let rows = narrow_rows(&self.rows, needle);

        (!rows.is_empty()).then(|| Effect {
            name: self.name.clone(),
            rows,
        })
    }
}

/// One thing that has controls: a strip, a track, or the desk itself, which
/// has no name of its own beyond its group's.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entity {
    pub(crate) name: Option<String>,
    pub(crate) color: api::Color,
    pub(crate) rows: Vec<Row>,
    pub(crate) effects: Vec<Effect>,
}

impl Entity {
    /// The same as [`Effect::narrowed`], one level up.
    fn narrowed(&self, needle: &str) -> Option<Self> {
        let named = self
            .name
            .as_ref()
            .is_some_and(|name| name.to_lowercase().contains(needle));

        if needle.is_empty() || named {
            return Some(self.clone());
        }

        let rows = narrow_rows(&self.rows, needle);

        let effects = self
            .effects
            .iter()
            .filter_map(|effect| effect.narrowed(needle))
            .collect::<Vec<_>>();

        (!rows.is_empty() || !effects.is_empty()).then(|| Entity {
            name: self.name.clone(),
            color: self.color,
            rows,
            effects,
        })
    }
}

/// A run of entities of one family.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Group {
    pub(crate) family: Family,
    pub(crate) entities: Vec<Entity>,
}

fn narrow_rows(rows: &[Row], needle: &str) -> Vec<Row> {
    rows.iter()
        .filter(|row| row.matches(needle))
        .cloned()
        .collect()
}

/// **What is left of `groups` narrowed to one family and to some typed
/// text.** Text matching a strip's or an effect's name keeps everything under
/// it; otherwise a control is kept by its own name or address.
pub(crate) fn narrow(groups: &[Group], family: Family, typed: &str) -> Vec<Group> {
    let needle = typed.trim().to_lowercase();

    groups
        .iter()
        .filter(|group| family == Family::All || group.family == family)
        .filter_map(|group| {
            let entities = group
                .entities
                .iter()
                .filter_map(|entity| entity.narrowed(&needle))
                .collect::<Vec<_>>();

            (!entities.is_empty()).then(|| Group {
                family: group.family,
                entities,
            })
        })
        .collect()
}

/// One row for each address the desk can read.
fn rows(
    global: &Global,
    l10n: &Phrases,
    addresses: impl IntoIterator<Item = ControlAddress>,
) -> Vec<Row> {
    addresses
        .into_iter()
        .filter_map(|address| {
            let reading = address.read(global, l10n)?;
            let name = short_name(global, l10n, address)?;

            Some(Row {
                address,
                name,
                value: reading.text,
            })
        })
        .collect()
}

/// **Everything the desk has to offer**, grouped by family in the order
/// [`Family::ALL`] lists them, with each strip's effects under it.
pub(crate) fn gather(global: &Global, l10n: &Phrases) -> Vec<Group> {
    let mut groups = Family::ALL[1..]
        .iter()
        .map(|&family| Group {
            family,
            entities: Vec::new(),
        })
        .collect::<Vec<_>>();

    let mut push = |family: Family, entity: Entity| {
        if entity.rows.is_empty() && entity.effects.is_empty() {
            return;
        }

        if let Some(group) = groups.iter_mut().find(|group| group.family == family) {
            group.entities.push(entity);
        }
    };

    for (strip, name) in strips(global, l10n, "") {
        let family = match strip {
            ControlStrip::Port {
                direction: Direction::Input,
                ..
            } => Family::Inputs,
            ControlStrip::Port {
                direction: Direction::Output,
                ..
            } => Family::Outputs,
            ControlStrip::Bus { .. } | ControlStrip::Send { .. } => Family::Buses,
            ControlStrip::Dca { .. } => Family::Dcas,
        };

        let (_, _, style) = strip_look(global, l10n, strip);

        let effects = effects(global, l10n, strip)
            .into_iter()
            .map(|(host, plugin, name)| Effect {
                name,
                rows: rows(global, l10n, effect_controls(global, l10n, host, plugin)),
            })
            .filter(|effect| !effect.rows.is_empty())
            .collect();

        let entity = Entity {
            name: Some(name),
            color: style.color,
            rows: rows(
                global,
                l10n,
                controls(global, l10n, strip)
                    .into_iter()
                    .map(|(address, _)| address),
            ),
            effects,
        };

        push(family, entity);
    }

    let tracks = {
        let tracks = global.tracks().borrow();
        let mut tracks = tracks
            .values()
            .map(|track| (track.order, track.id, track.name.clone(), track.style.color))
            .collect::<Vec<_>>();

        tracks.sort_by_key(|&(order, id, ..)| (order, id));
        tracks
    };

    for (_, track, name, color) in tracks {
        let addresses = TrackControl::ALL
            .into_iter()
            .map(|control| ControlAddress::Track { track, control });

        push(
            Family::Tracks,
            Entity {
                name: Some(name),
                color,
                rows: rows(global, l10n, addresses),
                effects: Vec::new(),
            },
        );
    }

    push(
        Family::Desk,
        Entity {
            name: None,
            color: api::Color::EMPTY,
            rows: rows(global, l10n, globals(global, l10n, "")),
            effects: Vec::new(),
        },
    );

    groups.retain(|group| !group.entities.is_empty());
    groups
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    Search(String),
    Family(Family),
}

/// **Every control there is, findable.** Each row carries its address, so a
/// right-click on it offers what a right-click on the control itself does:
/// putting it on a surface, learning it from MIDI, copying its address.
pub(crate) struct ControlList {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    _tracks: Listener<Change<api::TrackId>>,
    _plugins: Listener<Change<api::ChainHost>>,
    _transport: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
    search: String,
    family: Family,
}

impl Component for ControlList {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();
        let (global, _global_handle) = link_ctx::<Self, Global>(link, Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(link, link.callback(Msg::SetL10n));

        Self {
            _ports: global.on_ports(link.callback(|_| Msg::Changed)),
            _buses: global.on_buses(link.callback(|_| Msg::Changed)),
            _dcas: global.on_dcas(link.callback(|_| Msg::Changed)),
            _tracks: global.on_tracks(link.callback(|_| Msg::Changed)),
            _plugins: global.on_plugins(link.callback(|_| Msg::Changed)),
            _transport: global.on_transport(link.callback(|()| Msg::Changed)),
            _config: global.on_config(link.callback(|_| Msg::Changed)),
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            search: String::new(),
            family: Family::All,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => true,
            Msg::Search(search) => {
                let changed = self.search != search;
                self.search = search;
                changed
            }
            Msg::Family(family) => {
                let changed = self.family != family;
                self.family = family;
                changed
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let all = gather(&self.global, &self.l10n);
        let shown = narrow(&all, self.family, &self.search);

        let options = Family::ALL
            .into_iter()
            .map(|family| Choice::new(family, self.l10n.text(family.label())).key(family.slug()))
            .collect::<Vec<_>>();

        let body = match shown.is_empty() {
            true => html! {
                <p class="empty-note inset" data-test="control-list-empty">
                    {self.l10n.text(if all.is_empty() { "controls-none" } else { "controls-none-found" })}
                </p>
            },
            false => shown.iter().map(|group| self.group(group)).collect(),
        };

        html! {
            <column class="control-list-page">
                <div class="control-list-bar">
                    <TextInput
                        value={self.search.clone()}
                        placeholder={self.l10n.text("controls-search")}
                        title={self.l10n.text("controls-search-hint")}
                        test="control-list-search"
                        oninput={link.callback(Msg::Search)}
                        onreset={link.callback(|()| Msg::Search(String::new()))}
                    />
                    <Select<Family>
                        current={self.family}
                        {options}
                        prompt={self.l10n.text("controls-family")}
                        test="control-list-family"
                        class="control-list-family"
                        onchange={link.callback(Msg::Family)}
                    />
                </div>

                <div class="control-list" data-test="control-list">
                    {body}
                </div>
            </column>
        }
    }
}

impl ControlList {
    fn group(&self, group: &Group) -> Html {
        html! {
            <section
                class="control-group"
                data-test="control-group"
                data-family={group.family.slug()}
                key={group.family.slug()}
            >
                <h3 class="control-group-label">{self.l10n.text(group.family.label())}</h3>
                { for group.entities.iter().map(|entity| self.entity(entity)) }
            </section>
        }
    }

    fn entity(&self, entity: &Entity) -> Html {
        html! {
            <div
                data-test="control-entity"
                data-name={entity.name.clone()}
            >
                if let Some(name) = &entity.name {
                    <div class="control-entity-name" data-test="control-entity-name">
                        <Swatch color={entity.color} />
                        <span class="control-entity-text">{name.clone()}</span>
                    </div>
                }
                { for entity.rows.iter().map(|r| row(r, false)) }
                { for entity.effects.iter().map(|effect| html! {
                    <div
                        data-test="control-effect"
                        data-name={effect.name.clone()}
                    >
                        <div class="control-effect-name" data-test="control-effect-name">
                            <icon name="puzzle-piece" class="menu-glyph" aria-hidden="true" />
                            <span class="control-entity-text">{effect.name.clone()}</span>
                        </div>
                        { for effect.rows.iter().map(|r| row(r, true)) }
                    </div>
                }) }
            </div>
        }
    }
}

fn row(row: &Row, nested: bool) -> Html {
    let address = row.address.to_string();

    html! {
        <div
            class={classes!("control-row", nested.then_some("nested"))}
            data-test="control-row"
            data-control={address.clone()}
            title={address.clone()}
        >
            <span class="control-row-name">{row.name.clone()}</span>
            <span class="control-row-address">{address}</span>
            <span class="control-row-value" data-test="control-row-value">{row.value.clone()}</span>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use api::{BusId, ControlStrip, Direction, PortId, StripControl};

    use super::{ControlAddress, Effect, Entity, Family, Group, Row, narrow};

    fn row(strip: ControlStrip, control: StripControl, name: &str) -> Row {
        Row {
            address: ControlAddress::Strip { strip, control },
            name: name.to_owned().into(),
            value: String::new(),
        }
    }

    fn desk() -> Vec<Group> {
        let kick = ControlStrip::Port {
            direction: Direction::Input,
            port: PortId::new(1),
        };

        let verb = ControlStrip::Bus { bus: BusId::new(2) };

        vec![
            Group {
                family: Family::Inputs,
                entities: vec![Entity {
                    name: Some("Kick".to_owned()),
                    color: api::Color::EMPTY,
                    rows: vec![
                        row(kick, StripControl::Gain, "Gain"),
                        row(kick, StripControl::Mute, "Mute"),
                    ],
                    effects: vec![Effect {
                        name: "Compressor".into(),
                        rows: vec![row(kick, StripControl::Trim, "Threshold")],
                    }],
                }],
            },
            Group {
                family: Family::Buses,
                entities: vec![Entity {
                    name: Some("Reverb".to_owned()),
                    color: api::Color::EMPTY,
                    rows: vec![row(verb, StripControl::Gain, "Gain")],
                    effects: Vec::new(),
                }],
            },
        ]
    }

    fn names(groups: &[Group]) -> Vec<String> {
        let mut out = Vec::new();

        for group in groups {
            for entity in &group.entities {
                let entity_name = entity.name.clone().unwrap_or_default();

                for row in &entity.rows {
                    out.push(format!("{entity_name}/{}", row.name));
                }

                for effect in &entity.effects {
                    for row in &effect.rows {
                        out.push(format!("{entity_name}/{}/{}", effect.name, row.name));
                    }
                }
            }
        }

        out
    }

    #[test]
    fn nothing_typed_keeps_everything() {
        let desk = desk();
        assert_eq!(narrow(&desk, Family::All, "  "), desk);
    }

    #[test]
    fn a_family_keeps_only_its_group() {
        let narrowed = narrow(&desk(), Family::Buses, "");
        assert_eq!(names(&narrowed), ["Reverb/Gain"]);
    }

    #[test]
    fn a_strips_name_keeps_everything_on_it() {
        let narrowed = narrow(&desk(), Family::All, "KICK");
        assert_eq!(
            names(&narrowed),
            ["Kick/Gain", "Kick/Mute", "Kick/Compressor/Threshold"]
        );
    }

    #[test]
    fn a_controls_name_keeps_it_under_its_owner() {
        let narrowed = narrow(&desk(), Family::All, "gain");
        assert_eq!(names(&narrowed), ["Kick/Gain", "Reverb/Gain"]);
    }

    #[test]
    fn an_effects_name_keeps_it_and_only_it() {
        let narrowed = narrow(&desk(), Family::All, "compress");
        assert_eq!(names(&narrowed), ["Kick/Compressor/Threshold"]);
    }

    #[test]
    fn an_address_is_matched_too() {
        let narrowed = narrow(&desk(), Family::All, "/mute");
        assert_eq!(names(&narrowed), ["Kick/Mute"]);
    }

    #[test]
    fn a_family_and_text_that_share_nothing_leave_nothing() {
        assert!(narrow(&desk(), Family::Tracks, "").is_empty());
        assert!(narrow(&desk(), Family::Buses, "kick").is_empty());
    }
}
