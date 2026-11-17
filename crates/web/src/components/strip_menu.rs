//! **Where a strip goes, wherever it is named.**
//!
//! The strip-side twin of [`ControllerMenu`](super::ControllerMenu): a name
//! of a port, bus or DCA drawn outside the mixer opens this, and every row is
//! somewhere to go, never something to change. The strip's own menu draws the
//! same places beside its edit-only presses, so the two cannot drift apart.

use api::ChainHost;
use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{ConfigTarget, StripKey, StripTarget, Wired};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::state::use_changes;
use crate::ui::{ContextMenu, MenuRow, OpenWindows, RoutingAxis, RoutingFilter, WindowKind};

/// **One place a strip can be gone to.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Settings(ConfigTarget),
    LinksIn(WindowKind),
    LinksOut(WindowKind),
    Effects(ChainHost),
    Rules(WindowKind),
    Traffic(api::MidiSubject),
    Stored(api::RawTarget),
}

impl Place {
    /// The handle a row going here is found by, the same in both menus.
    pub(crate) fn test(self) -> &'static str {
        match self {
            Place::Settings(_) => "config",
            Place::LinksIn(_) => "routes-in",
            Place::LinksOut(_) => "routes-out",
            Place::Effects(_) => "routes-chain",
            Place::Rules(_) => "rules",
            Place::Traffic(_) => "traffic",
            Place::Stored(_) => "raw",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Place::Settings(_) => "cog-6-tooth",
            Place::LinksIn(_) => "arrow-right-end-on-rectangle",
            Place::LinksOut(_) => "arrow-right-start-on-rectangle",
            Place::Effects(host) => WindowKind::Routing(RoutingFilter::chain(host)).icon(),
            Place::Rules(window) => window.icon(),
            Place::Traffic(_) => WindowKind::MidiMonitor(None).icon(),
            Place::Stored(target) => WindowKind::Raw(target).icon(),
        }
    }

    /// What hovering a row going here says.
    pub(crate) fn hint(self) -> &'static str {
        match self {
            Place::Settings(_) => "strip-config",
            Place::LinksIn(_) => "strip-routes-in",
            Place::LinksOut(_) => "strip-routes-out",
            Place::Effects(_) => "strip-routes-chain",
            Place::Rules(_) => "strip-rules",
            Place::Traffic(api::MidiSubject::Bus { .. }) => "strip-watch-midi-bus",
            Place::Traffic(_) => "strip-watch-midi",
            Place::Stored(_) => "strip-raw",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Place::Settings(_) => "strip-ref-config",
            Place::LinksIn(_) => "strip-routes-in-name",
            Place::LinksOut(_) => "strip-routes-out-name",
            Place::Effects(_) => "strip-routes-chain-name",
            Place::Rules(_) => "strip-rules-name",
            Place::Traffic(_) => "strip-ref-traffic",
            Place::Stored(_) => "strip-ref-raw",
        }
    }

    /// Open the window this place is in.
    pub(crate) fn go(self, windows: &OpenWindows) {
        match self {
            Place::Settings(target) => windows.edit(target),
            Place::LinksIn(window) | Place::LinksOut(window) | Place::Rules(window) => {
                windows.show(window)
            }
            Place::Effects(host) => windows.show_routing(RoutingFilter::chain(host)),
            Place::Traffic(subject) => windows.show(WindowKind::MidiMonitor(Some(subject))),
            Place::Stored(target) => windows.show(WindowKind::Raw(target)),
        }
    }

    /// The row going here, with its word.
    pub(crate) fn row(self, l10n: &Phrases, onclick: Callback<MouseEvent>) -> MenuRow {
        MenuRow::new(
            self.test(),
            self.icon(),
            l10n.text(self.hint()),
            l10n.text(self.label()),
            onclick,
        )
    }

    /// The row going here as a glyph alone, for a menu's glyph bar.
    pub(crate) fn glyph(self, l10n: &Phrases, onclick: Callback<MouseEvent>) -> MenuRow {
        MenuRow::glyph(self.test(), self.icon(), l10n.text(self.hint()), onclick)
    }
}

/// **Every place one strip can be gone to**, each `None` where it does not
/// apply to that strip.
///
/// Traffic is offered only while the strip is being watched: until then the
/// window has nothing of it to show, and taking the watch is a change, which
/// stays on the strip's own menu.
pub(crate) struct Places {
    pub(crate) settings: Place,
    pub(crate) stored: Place,
    pub(crate) links_in: Option<Place>,
    pub(crate) links_out: Option<Place>,
    pub(crate) effects: Option<Place>,
    pub(crate) rules: Option<Place>,
    pub(crate) traffic: Option<Place>,
}

impl Places {
    pub(crate) fn of(global: &Global, target: StripTarget) -> Self {
        let wired = target.wired();

        let signal = wired.and_then(|wired| match wired {
            Wired::Port(_, id) => global.ports().borrow().get(&id).map(|p| p.capabilities()),
            Wired::Bus(id) => global.buses().borrow().get(&id).map(|b| b.capabilities()),
        });

        let matrix = |axis: RoutingAxis| {
            wired.map(|wired| WindowKind::Routing(wired.matrix(axis, signal.unwrap_or_default())))
        };

        // A chain needs something to run on: audio channels, or - on a bus,
        // which merges the events of everything sent to it - the notes it
        // carries.
        let effects = target.host().filter(|&host| match host {
            ChainHost::Port { id } => global
                .ports()
                .borrow()
                .get(&id)
                .is_some_and(|port| port.kind.channels() != 0),
            ChainHost::Bus { id } => global
                .buses()
                .borrow()
                .get(&id)
                .is_some_and(|bus| bus.kind.channels() != 0 || bus.capabilities().events),
        });

        let traffic = target
            .watchable(global)
            .filter(|&watching| {
                global
                    .configs()
                    .borrow()
                    .get(&api::MidiWatch::key(watching))
                    .and_then(api::MidiWatch::decode)
                    .is_some()
            })
            .map(|watching| match watching {
                api::MidiWatchTarget::Port { id } => api::MidiSubject::Port { id },
                api::MidiWatchTarget::Bus { id } => api::MidiSubject::Bus { id },
            });

        Self {
            settings: Place::Settings(target.config()),
            stored: Place::Stored(target.raw()),
            links_in: matrix(RoutingAxis::To).map(Place::LinksIn),
            links_out: matrix(RoutingAxis::From).map(Place::LinksOut),
            effects: effects.map(Place::Effects),
            rules: target.rules().map(Place::Rules),
            traffic: traffic.map(Place::Traffic),
        }
    }
}

/// The strip a control address is on, where it is on one.
pub(crate) fn control_strip(address: api::ControlAddress) -> Option<StripTarget> {
    let api::ControlAddress::Strip { strip, .. } = address else {
        return None;
    };

    Some(match strip {
        api::ControlStrip::Port { direction, port } => StripTarget::Port(direction, port),
        api::ControlStrip::Send { bus, port } => StripTarget::Send(bus, port),
        api::ControlStrip::Bus { bus } => StripTarget::Bus(bus),
        api::ControlStrip::Dca { dca } => StripTarget::Dca(dca),
    })
}

/// What a strip is called, or `None` where it is no longer on the desk.
fn strip_name(global: &Global, target: StripTarget) -> Option<String> {
    match target.key() {
        StripKey::Port(_, id) => global.ports().borrow().get(&id).map(|p| p.name.clone()),
        StripKey::Bus(id) => global.buses().borrow().get(&id).map(|b| b.name.clone()),
        StripKey::Dca(id) => global.dcas().borrow().get(&id).map(|d| d.name.clone()),
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct StripMenuProps {
    pub(crate) target: StripTarget,
    /// Where the pointer opened it; `None` stands it on `anchor`.
    #[prop_or_default]
    pub(crate) at: Option<(f64, f64)>,
    #[prop_or_default]
    pub(crate) anchor: NodeRef,
    pub(crate) on_close: Callback<()>,
}

/// **The menu a strip's name opens away from the mixer.**
#[function_component]
pub(crate) fn StripMenu(props: &StripMenuProps) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();
    let windows = use_ctx::<OpenWindows>();

    use_changes(|on| global.on_ports(on));
    use_changes(|on| global.on_buses(on));
    use_changes(|on| global.on_dcas(on));

    let target = props.target;

    let Some(name) = strip_name(&global, target) else {
        return Html::default();
    };

    let places = Places::of(&global, target);

    let row = |place: Place| {
        let windows = windows.clone();
        let on_close = props.on_close.clone();

        place
            .row(
                &l10n,
                Callback::from(move |_: MouseEvent| {
                    place.go(&windows);
                    on_close.emit(());
                }),
            )
            .render()
    };

    let wiring = [
        places.links_in,
        places.links_out,
        places.effects,
        places.rules,
    ]
    .into_iter()
    .flatten()
    .map(row)
    .collect::<Vec<_>>();

    let traffic = places.traffic.map(row);

    html! {
        <ContextMenu
            icon={target.icon()}
            prompt={AttrValue::from(name)}
            test="strip-ref-menu"
            at={props.at}
            anchor={props.anchor.clone()}
            restore_focus=true
            on_close={props.on_close.clone()}
        >
            <menu-group>
                {row(places.settings)}
                {row(places.stored)}
            </menu-group>

            if !wiring.is_empty() {
                <menu-label>{l10n.text("strip-wiring-title")}</menu-label>
                <menu-group>{for wiring}</menu-group>
            }

            if traffic.is_some() {
                <menu-label>{l10n.text("strip-inspect-title")}</menu-label>
                <menu-group>{for traffic}</menu-group>
            }
        </ContextMenu>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct StripNameProps {
    pub(crate) target: StripTarget,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) style: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    pub(crate) name: AttrValue,
}

/// **A strip named outside the mixer, pressed to go to it.** A click or the
/// context menu opens [`StripMenu`] where the pointer is; a key opens it under
/// the name.
#[function_component]
pub(crate) fn StripName(props: &StripNameProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let open = use_state(|| None::<Option<(f64, f64)>>);
    let anchor = use_node_ref();

    let opener = |context: bool| {
        let open = open.clone();

        Callback::from(move |e: MouseEvent| {
            if context {
                e.prevent_default();
            }

            e.stop_propagation();

            let pointer = !(e.client_x() == 0 && e.client_y() == 0) && (context || e.detail() > 0);
            let at = pointer.then(|| (f64::from(e.client_x()), f64::from(e.client_y())));
            open.set(Some(at));
        })
    };

    let menu = open.as_ref().map(|&at| {
        let open = open.clone();

        html! {
            <StripMenu
                target={props.target}
                {at}
                anchor={anchor.clone()}
                on_close={Callback::from(move |()| open.set(None))} />
        }
    });

    html! {
        <>
            <button
                ref={anchor.clone()}
                type="button"
                class={classes!(class::STRIP_REF, props.class.clone(), open.is_some().then_some(class::ACTIVE))}
                style={props.style.clone()}
                title={l10n.text("strip-ref-open")}
                aria-haspopup="menu"
                aria-expanded={open.is_some().to_string()}
                data-test={props.test.clone()}
                onclick={opener(false)}
                oncontextmenu={opener(true)}
            >
                {props.name.clone()}
            </button>
            {menu}
        </>
    }
}
