//! Every control the desk has, under the thing it belongs to, as the server
//! lists them for the command line and the HTTP API too.

use api::{ControlStrip, EntityKind};
use sockel::{Align, ClusterProps, Gap, Justify, stack};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::address_field::strip_look;
use crate::components::{Choice, ControlAddress, ControlAddressExt, Select, Swatch, TextInput};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};

/// How long a burst of changes is let settle before the listing is asked for
/// again, so a fader being dragged does not ask once per step.
const SETTLE_MS: i32 = 150;

/// Which kind of thing the list is narrowed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    All,
    Inputs,
    Outputs,
    Buses,
    Dcas,
    Tracks,
    Routing,
    Desk,
}

impl Family {
    /// In the order the picker offers them, which is the order the list draws
    /// its groups in.
    const ALL: [Family; 8] = [
        Family::All,
        Family::Inputs,
        Family::Outputs,
        Family::Buses,
        Family::Dcas,
        Family::Tracks,
        Family::Routing,
        Family::Desk,
    ];

    /// The family an entity of `kind` stands in, or `None` for one that is
    /// drawn under the entity it stands on.
    fn of(kind: EntityKind) -> Option<Family> {
        Some(match kind {
            EntityKind::Input => Family::Inputs,
            EntityKind::Output => Family::Outputs,
            EntityKind::Bus => Family::Buses,
            EntityKind::Dca => Family::Dcas,
            EntityKind::Track => Family::Tracks,
            EntityKind::Routing => Family::Routing,
            EntityKind::Desk => Family::Desk,
            EntityKind::Send | EntityKind::Effect => return None,
        })
    }

    /// Whether the group's own title already names the one entity in it.
    fn unnamed(self) -> bool {
        matches!(self, Family::Routing | Family::Desk)
    }

    /// What a test picks this family by.
    fn slug(self) -> &'static str {
        match self {
            Family::All => "all",
            Family::Inputs => "inputs",
            Family::Outputs => "outputs",
            Family::Buses => "buses",
            Family::Dcas => "dcas",
            Family::Tracks => "tracks",
            Family::Routing => "routing",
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
            Family::Routing => "window-routing",
            Family::Desk => "controls-family-desk",
        }
    }
}

/// One control as the list draws it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) address: AttrValue,
    pub(crate) name: AttrValue,
    pub(crate) value: String,
}

impl Row {
    fn matches(&self, needle: &str) -> bool {
        self.name.to_lowercase().contains(needle) || self.address.to_lowercase().contains(needle)
    }
}

/// What a [`Child`] is to the entity it stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChildKind {
    Effect,
    Send,
}

impl ChildKind {
    fn test(self) -> &'static str {
        match self {
            ChildKind::Effect => "control-effect",
            ChildKind::Send => "control-send",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            ChildKind::Effect => "puzzle-piece",
            ChildKind::Send => "arrow-right",
        }
    }
}

/// One thing standing on an entity, an effect on a strip or a strip's send to
/// a bus, and its controls.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Child {
    pub(crate) kind: ChildKind,
    pub(crate) name: AttrValue,
    pub(crate) rows: Vec<Row>,
}

impl Child {
    /// What of this is left once narrowed to `needle`: all of it where its
    /// name matches, otherwise only the controls that do.
    fn narrowed(&self, needle: &str) -> Option<Self> {
        if self.name.to_lowercase().contains(needle) {
            return Some(self.clone());
        }

        let rows = narrow_rows(&self.rows, needle);

        (!rows.is_empty()).then(|| Child {
            kind: self.kind,
            name: self.name.clone(),
            rows,
        })
    }
}

/// One thing that has controls: a strip, a track, or what has no name of its
/// own beyond its group's, the routing and the desk itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entity {
    pub(crate) name: Option<AttrValue>,
    pub(crate) color: api::Color,
    pub(crate) rows: Vec<Row>,
    pub(crate) children: Vec<Child>,
}

impl Entity {
    /// The same as [`Child::narrowed`], one level up.
    fn narrowed(&self, needle: &str) -> Option<Self> {
        let named = self
            .name
            .as_ref()
            .is_some_and(|name| name.to_lowercase().contains(needle));

        if needle.is_empty() || named {
            return Some(self.clone());
        }

        let rows = narrow_rows(&self.rows, needle);

        let children = self
            .children
            .iter()
            .filter_map(|child| child.narrowed(needle))
            .collect::<Vec<_>>();

        (!rows.is_empty() || !children.is_empty()).then(|| Entity {
            name: self.name.clone(),
            color: self.color,
            rows,
            children,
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

            (!entities.is_empty()).then_some(Group {
                family: group.family,
                entities,
            })
        })
        .collect()
}

/// **The server's listing as the window draws it**: grouped by family in the
/// order [`Family::ALL`] lists them, the listing's own order within each, and
/// sends and effects under what they stand on. `look` names and colours an
/// entity, and `row` draws one parameter.
pub(crate) fn arrange(
    listing: &[api::Entity],
    look: impl Fn(&api::Entity) -> (AttrValue, api::Color),
    row: impl Fn(&api::Param) -> Row,
) -> Vec<Group> {
    let mut groups = Family::ALL[1..]
        .iter()
        .map(|&family| Group {
            family,
            entities: Vec::new(),
        })
        .collect::<Vec<_>>();

    let mut placed = Vec::<(&str, usize, usize)>::new();

    for entity in listing {
        let (name, color) = look(entity);
        let rows = entity.params.iter().map(&row).collect::<Vec<_>>();

        match Family::of(entity.kind) {
            Some(family) => {
                let Some(at) = groups.iter().position(|group| group.family == family) else {
                    continue;
                };

                let group = &mut groups[at];

                placed.push((entity.id.as_str(), at, group.entities.len()));

                group.entities.push(Entity {
                    name: (!family.unnamed()).then_some(name),
                    color,
                    rows,
                    children: Vec::new(),
                });
            }
            None => {
                let kind = match entity.kind {
                    EntityKind::Send => ChildKind::Send,
                    _ => ChildKind::Effect,
                };

                let parent = placed
                    .iter()
                    .find(|(id, ..)| Some(*id) == entity.parent.as_deref());

                let Some(&(_, group, at)) = parent else {
                    continue;
                };

                if rows.is_empty() {
                    continue;
                }

                groups[group].entities[at]
                    .children
                    .push(Child { kind, name, rows });
            }
        }
    }

    for group in &mut groups {
        group
            .entities
            .retain(|entity| !entity.rows.is_empty() || !entity.children.is_empty());
    }

    groups.retain(|group| !group.entities.is_empty());
    groups
}

/// The address the first of an entity's parameters stands at, which tells
/// what the entity is on this side.
fn owner(entity: &api::Entity) -> Option<ControlAddress> {
    entity.params.first()?.address.parse().ok()
}

/// An entity's name and colour as the rest of the page shows them, or as the
/// server wrote them where this side does not know it.
fn look(global: &Global, l10n: &Phrases, entity: &api::Entity) -> (AttrValue, api::Color) {
    let named = AttrValue::from(entity.name.clone());

    match owner(entity) {
        Some(ControlAddress::Strip { strip, .. }) => {
            let (_, _, style) = strip_look(global, l10n, strip);

            let name = match strip {
                ControlStrip::Send { bus, port } => {
                    let port = global.ports().borrow().get(&port).map(|p| p.name.clone());
                    let bus = global.buses().borrow().get(&bus).map(|b| b.name.clone());

                    match (port, bus) {
                        (Some(port), Some(bus)) => l10n
                            .msg(
                                "controls-send",
                                &args([("port", port.as_str()), ("bus", bus.as_str())]),
                            )
                            .to_string()
                            .into(),
                        _ => named,
                    }
                }
                _ => named,
            };

            (name, style.color)
        }
        Some(ControlAddress::Track { track, .. }) => {
            let color = global
                .tracks()
                .borrow()
                .get(&track)
                .map(|track| track.style.color)
                .unwrap_or(api::Color::EMPTY);

            (named, color)
        }
        Some(
            ControlAddress::Plugin { host, plugin, .. }
            | ControlAddress::Param { host, plugin, .. },
        ) => {
            let title = global
                .plugins()
                .borrow()
                .chain(host)
                .iter()
                .find(|held| held.id == plugin)
                .map(|held| held.title(l10n));

            (title.unwrap_or(named), api::Color::EMPTY)
        }
        _ => (named, api::Color::EMPTY),
    }
}

/// One parameter, named and read the way the rest of the page names and reads
/// it, or as the server wrote it where this side cannot.
fn row(global: &Global, l10n: &Phrases, param: &api::Param) -> Row {
    let read = param
        .address
        .parse::<ControlAddress>()
        .ok()
        .and_then(|address| Some((address, address.read(global, l10n)?)));

    let Some((address, reading)) = read else {
        return Row {
            address: param.address.clone().into(),
            name: match param.label.is_empty() {
                true => param.name.clone().into(),
                false => param.label.clone().into(),
            },
            value: param.text.clone(),
        };
    };

    let named = crate::components::named(address, &reading, l10n);

    // Under its owner a control goes by its short caption, but every crossing
    // shares the one caption, so a crossing goes by what it joins.
    let name = match address {
        ControlAddress::Route { route } => crossing_name(l10n, named.name, route),
        ControlAddress::Strip { .. } | ControlAddress::Global { .. } => named.name,
        _ => named.caption.unwrap_or(named.name),
    };

    Row {
        address: param.address.clone().into(),
        name,
        value: reading.text,
    }
}

/// A crossing by what it joins, and by which channel of each end where it
/// covers only one, so the crossings of one pair tell apart.
fn crossing_name(l10n: &Phrases, joins: AttrValue, route: api::RouteAddress) -> AttrValue {
    let (from, to) = route.channels();

    if from.is_none() && to.is_none() {
        return joins;
    }

    let end = |channel: Option<usize>| match channel {
        Some(channel) => (channel + 1).to_string(),
        None => l10n.text("controls-crossing-all").to_string(),
    };

    l10n.msg(
        "controls-crossing-ends",
        &args([
            ("route", joins.to_string()),
            ("from", end(from)),
            ("to", end(to)),
        ]),
    )
    .to_string()
    .into()
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    Settled,
    Listed(u64, api::ListEntitiesResponse),
    Reconnected,
    Search(String),
    Family(Family),
}

/// **Every control there is, findable.** What is listed is what the server
/// lists, so the window, `livemixctl` and the HTTP API agree; each row carries
/// its address, so a right-click on it offers what a right-click on the
/// control itself does: putting it on a surface, learning it from MIDI,
/// copying its address.
pub(crate) struct ControlList {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _listeners: Vec<Listener<()>>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    _tracks: Listener<Change<api::TrackId>>,
    _plugins: Listener<Change<api::ChainHost>>,
    _config: Listener<Change<api::ConfigKey>>,
    listing: Vec<api::Entity>,
    listed: bool,
    /// The listing asked for last; an answer to any other is stale.
    asked: u64,
    /// Whether an answer is still awaited, and whether the desk changed while
    /// it was, so one more is wanted once it comes.
    waiting: bool,
    again: bool,
    settling: bool,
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

        let mut this = Self {
            _listeners: vec![
                global.on_transport(link.callback(|()| Msg::Changed)),
                global.on_graph(link.callback(|()| Msg::Changed)),
                global.on_order(link.callback(|()| Msg::Changed)),
                global.on_connection(link.callback(|()| Msg::Reconnected)),
            ],
            _ports: global.on_ports(link.callback(|_| Msg::Changed)),
            _buses: global.on_buses(link.callback(|_| Msg::Changed)),
            _dcas: global.on_dcas(link.callback(|_| Msg::Changed)),
            _tracks: global.on_tracks(link.callback(|_| Msg::Changed)),
            _plugins: global.on_plugins(link.callback(|_| Msg::Changed)),
            _config: global.on_config(link.callback(|_| Msg::Changed)),
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            listing: Vec::new(),
            listed: false,
            asked: 0,
            waiting: false,
            again: false,
            settling: false,
            search: String::new(),
            family: Family::All,
        };

        this.ask(ctx);
        this
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => {
                if !self.settling {
                    self.settling = true;
                    crate::ui::later(SETTLE_MS, ctx.link().callback(|()| Msg::Settled));
                }

                true
            }
            Msg::Settled => {
                self.settling = false;
                self.ask(ctx);
                false
            }
            Msg::Listed(asked, response) => {
                if asked != self.asked {
                    return false;
                }

                self.waiting = false;

                match response.error {
                    Some(error) => tracing::warn!("Could not list the desk's controls: {error}"),
                    None => {
                        self.listing = response.entities;
                        self.listed = true;
                    }
                }

                if std::mem::take(&mut self.again) {
                    self.ask(ctx);
                }

                true
            }
            Msg::Reconnected => {
                self.waiting = false;
                self.again = false;
                self.ask(ctx);
                false
            }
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

        let all = arrange(
            &self.listing,
            |entity| look(&self.global, &self.l10n, entity),
            |param| row(&self.global, &self.l10n, param),
        );

        let shown = narrow(&all, self.family, &self.search);

        let options = Family::ALL
            .into_iter()
            .map(|family| Choice::new(family, self.l10n.text(family.label())).key(family.slug()))
            .collect::<Vec<_>>();

        let body = match (self.listed, shown.is_empty()) {
            (false, _) => Html::default(),
            (true, true) => html! {
                <p class={classes!(class::EMPTY_NOTE, class::INSET)} data-test="control-list-empty">
                    {self.l10n.text(if all.is_empty() { "controls-none" } else { "controls-none-found" })}
                </p>
            },
            (true, false) => shown
                .iter()
                .enumerate()
                .map(|(index, group)| self.group(group, index > 0))
                .collect(),
        };

        html! {
            <div class={classes!(stack(Gap::Tight), class::CONTROL_LIST_PAGE)}>
                <div class={sockel::ToolbarProps { band: true, search: true, ..Default::default() }.classes()}>
                    <TextInput
                        class={class::FILL}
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
                        class={class::CONTROL_LIST_FAMILY}
                        onchange={link.callback(Msg::Family)}
                    />
                </div>

                <div class={class::CONTROL_LIST} data-test="control-list">
                    {body}
                </div>
            </div>
        }
    }
}

impl ControlList {
    /// Ask the server for its listing, unless an answer is already awaited,
    /// in which case one more is asked for once it comes. Answers can come
    /// back in any order, so only one is ever out.
    fn ask(&mut self, ctx: &Context<Self>) {
        if self.waiting {
            self.again = true;
            return;
        }

        self.waiting = true;
        self.asked = self.asked.wrapping_add(1);

        let asked = self.asked;

        self.global.list_entities(
            ctx.link()
                .callback(move |response| Msg::Listed(asked, response)),
        );
    }

    fn group(&self, group: &Group, ruled: bool) -> Html {
        html! {
            <div
                class={classes!(stack(Gap::None), class::CONTROL_GROUP, ruled.then_some(class::RULED))}
                data-test="control-group"
                data-family={group.family.slug()}
                key={group.family.slug()}
            >
                <h3 class={class::CONTROL_GROUP_LABEL}>{self.l10n.text(group.family.label())}</h3>
                { for group.entities.iter().map(|entity| self.entity(entity)) }
            </div>
        }
    }

    fn entity(&self, entity: &Entity) -> Html {
        html! {
            <div
                data-test="control-entity"
                data-name={entity.name.clone()}
            >
                if let Some(name) = &entity.name {
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::CONTROL_ENTITY_NAME)} data-test="control-entity-name">
                        <Swatch color={entity.color} />
                        <span class={class::CONTROL_ENTITY_TEXT}>{name.clone()}</span>
                    </div>
                }
                { for entity.rows.iter().map(|r| row_html(r, false)) }
                { for entity.children.iter().map(|child| html! {
                    <div
                        data-test={child.kind.test()}
                        data-name={child.name.clone()}
                    >
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::CONTROL_CHILD_NAME)} data-test="control-child-name">
                            <icon name={child.kind.icon()} class={class::MENU_GLYPH} aria-hidden="true" />
                            <span class={class::CONTROL_ENTITY_TEXT}>{child.name.clone()}</span>
                        </div>
                        { for child.rows.iter().map(|r| row_html(r, true)) }
                    </div>
                }) }
            </div>
        }
    }
}

fn row_html(row: &Row, nested: bool) -> Html {
    html! {
        <div
            class={classes!(class::CONTROL_ROW, nested.then_some(class::NESTED))}
            data-test="control-row"
            data-control={row.address.clone()}
            title={row.address.clone()}
        >
            <span class={class::CONTROL_ROW_NAME}>{row.name.clone()}</span>
            <span class={class::CONTROL_ROW_ADDRESS}>{row.address.clone()}</span>
            <span class={class::CONTROL_ROW_VALUE} data-test="control-row-value">{row.value.clone()}</span>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use api::EntityKind;
    use yew::AttrValue;

    use super::{Child, ChildKind, Entity, Family, Group, Row, arrange, narrow};

    fn row(address: &str, name: &str) -> Row {
        Row {
            address: address.to_owned().into(),
            name: name.to_owned().into(),
            value: String::new(),
        }
    }

    fn desk() -> Vec<Group> {
        vec![
            Group {
                family: Family::Inputs,
                entities: vec![Entity {
                    name: Some("Kick".into()),
                    color: api::Color::EMPTY,
                    rows: vec![row("in:1/gain", "Gain"), row("in:1/mute", "Mute")],
                    children: vec![Child {
                        kind: ChildKind::Effect,
                        name: "Compressor".into(),
                        rows: vec![row("fx:in:1:3/threshold", "Threshold")],
                    }],
                }],
            },
            Group {
                family: Family::Buses,
                entities: vec![Entity {
                    name: Some("Reverb".into()),
                    color: api::Color::EMPTY,
                    rows: vec![row("bus:2/gain", "Gain")],
                    children: Vec::new(),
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

                for child in &entity.children {
                    for row in &child.rows {
                        out.push(format!("{entity_name}/{}/{}", child.name, row.name));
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

    fn entity(id: &str, kind: EntityKind, name: &str, parent: Option<&str>) -> api::Entity {
        let params = ["gain", "mute"]
            .into_iter()
            .map(|param| api::Param {
                address: format!("{id}/{param}"),
                name: param.to_owned(),
                label: String::new(),
                kind: api::ParamKind::Number,
                value: 0.0,
                min: 0.0,
                max: 1.0,
                unit: String::new(),
                text: String::new(),
                choices: Vec::new(),
            })
            .collect();

        api::Entity {
            id: id.to_owned(),
            kind,
            name: name.to_owned(),
            parent: parent.map(str::to_owned),
            params,
        }
    }

    fn arranged(listing: &[api::Entity]) -> Vec<Group> {
        arrange(
            listing,
            |entity| (AttrValue::from(entity.name.clone()), api::Color::EMPTY),
            |param| row(&param.address, &param.name),
        )
    }

    #[test]
    fn the_listing_is_grouped_with_what_stands_on_each_under_it() {
        let listing = [
            entity("global", EntityKind::Desk, "Desk", None),
            entity("route", EntityKind::Routing, "Routing", None),
            entity("bus:1", EntityKind::Bus, "main", None),
            entity("send:1:2", EntityKind::Send, "Ch 1 to main", Some("bus:1")),
            entity("in:2", EntityKind::Input, "Ch 1", None),
            entity("fx:in:2:7", EntityKind::Effect, "reverb", Some("in:2")),
            entity("fx:in:9:7", EntityKind::Effect, "lost", Some("in:9")),
        ];

        let groups = arranged(&listing);

        let families = groups.iter().map(|group| group.family).collect::<Vec<_>>();
        assert_eq!(
            families,
            [Family::Inputs, Family::Buses, Family::Routing, Family::Desk]
        );

        assert_eq!(
            names(&groups),
            [
                "Ch 1/gain",
                "Ch 1/mute",
                "Ch 1/reverb/gain",
                "Ch 1/reverb/mute",
                "main/gain",
                "main/mute",
                "main/Ch 1 to main/gain",
                "main/Ch 1 to main/mute",
                "/gain",
                "/mute",
                "/gain",
                "/mute",
            ]
        );

        let main = &groups[1].entities[0];
        assert_eq!(main.children[0].kind, ChildKind::Send);
        assert_eq!(groups[0].entities[0].children[0].kind, ChildKind::Effect);
        assert!(groups[2].entities[0].name.is_none());
        assert!(groups[3].entities[0].name.is_none());
    }

    #[test]
    fn an_entity_with_nothing_to_offer_is_left_out() {
        let mut empty = entity("dca:1", EntityKind::Dca, "Drums", None);
        empty.params.clear();

        let mut bare_send = entity("send:1:2", EntityKind::Send, "Ch 1 to main", Some("bus:1"));
        bare_send.params.clear();

        let mut bus = entity("bus:1", EntityKind::Bus, "main", None);
        bus.params.clear();

        assert!(arranged(&[empty]).is_empty());
        assert!(arranged(&[bus, bare_send]).is_empty());
    }
}
