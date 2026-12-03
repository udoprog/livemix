//! What arrives at every strip, side by side, whatever the strip then does
//! with it.

use api::{BusId, ChainHost, Direction, PortId, SampleTarget};

use sockel::{Align, ClusterProps, Gap, Justify, stack};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::LineMeter;
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::state::{Change, Listener};

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
}

/// One strip as this window draws it.
#[derive(PartialEq)]
struct Row {
    host: ChainHost,
    name: String,
    muted: bool,
}

pub(crate) struct Levels {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    sections: [Vec<Row>; 3],
}

impl Levels {
    /// Inputs, buses and outputs, each in the desk's order.
    fn sections(global: &Global) -> [Vec<Row>; 3] {
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();

        let mut ports = global
            .ports()
            .borrow()
            .values()
            .map(|port| {
                (
                    port.order,
                    port.direction,
                    Row {
                        host: ChainHost::Port { id: port.id },
                        name: port.name.clone(),
                        muted: port.fader.mute,
                    },
                )
            })
            .collect::<Vec<_>>();

        ports.sort_by_key(|&(order, ..)| order);

        for (_, direction, row) in ports {
            match direction {
                Direction::Input => inputs.push(row),
                Direction::Output => outputs.push(row),
            }
        }

        let mut buses = global
            .buses()
            .borrow()
            .values()
            .map(|bus| {
                (
                    bus.order,
                    Row {
                        host: ChainHost::Bus { id: bus.id },
                        name: bus.name.clone(),
                        muted: bus.fader.mute,
                    },
                )
            })
            .collect::<Vec<_>>();

        buses.sort_by_key(|&(order, _)| order);

        [
            inputs,
            buses.into_iter().map(|(_, row)| row).collect(),
            outputs,
        ]
    }

    fn row(&self, row: &Row) -> Html {
        html! {
            <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::LEVELS_ROW, class::INSET)} key={format!("{:?}", row.host)} data-test="levels-row">
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::LEVELS_LABEL)}>
                    <span class={classes!(class::LEVELS_NAME, row.muted.then_some(class::MUTED))}>{row.name.clone()}</span>
                    if row.muted {
                        <span class={class::LEVELS_MUTED} data-test="levels-muted">{self.l10n.text("levels-muted")}</span>
                    }
                </div>
                <LineMeter class={class::LEVELS_METER} target={Some(SampleTarget::Arriving { host: row.host })} />
            </div>
        }
    }
}

impl Component for Levels {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));

        global.watch_arriving();

        let sections = Self::sections(&global);

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _ports,
            _buses,
            sections,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => {
                let sections = Self::sections(&self.global);

                if self.sections == sections {
                    return false;
                }

                self.sections = sections;
                true
            }
        }
    }

    fn view(&self, _: &Context<Self>) -> Html {
        if self.sections.iter().all(Vec::is_empty) {
            return html! {
                <p class={class::EMPTY_PAGE}>{self.l10n.text("levels-empty")}</p>
            };
        }

        let headings = ["levels-inputs", "levels-buses", "levels-outputs"];

        html! {
            <div class={classes!(stack(Gap::Tight), class::LEVELS)} data-test="levels">
                {for self.sections.iter().zip(headings).filter(|(rows, _)| !rows.is_empty()).map(|(rows, heading)| html! {
                    <div class={classes!(stack(Gap::Tight), class::LEVELS_SECTION)}>
                        <span class={classes!(class::LEVELS_HEADING, class::INSET)}>{self.l10n.text(heading)}</span>
                        {for rows.iter().map(|row| self.row(row))}
                    </div>
                })}
            </div>
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.global.unwatch_arriving();
    }
}
