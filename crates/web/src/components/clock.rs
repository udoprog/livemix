//! The graph clock: the buffer size in the toolbar, and the vocabulary the
//! settings page describing it is written in.

use api::{GraphClockEvent, GraphConfig};

use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{InlineToggle, Number, NumberField};
use crate::ctx::{link_ctx, use_ctx};
use crate::l10n::{Phrases, args};
use crate::state::Listener;
use crate::ui::{ContextMenu, MenuItem};

/// The latency a quantum amounts to at a rate, to two decimals of a
/// millisecond.
pub(crate) fn latency_ms(quantum: u32, rate: Option<u32>) -> Option<String> {
    let rate = rate.filter(|&rate| rate != 0)?;
    let ms = f64::from(quantum) * 1000.0 / f64::from(rate);
    Some(format!("{ms:.2}"))
}

/// A latency the graph reported, in whole milliseconds at the clock it is
/// running at: one number where the range is one, both ends where it is not.
pub(crate) fn span_ms(l10n: &Phrases, span: &api::LatencySpan, clock: &GraphClockEvent) -> String {
    let (min, max) = span.nanos(clock.quantum, clock.rate);
    let ms = |ns: i64| format!("{:.0}", ns as f64 / 1e6);

    if ms(min) == ms(max) {
        return l10n.msg("clock-latency", &args([("ms", ms(max))]));
    }

    l10n.msg("latency-range", &args([("min", ms(min)), ("max", ms(max))]))
}

/// A quantum, with the latency it amounts to at `rate`, which is the number the
/// quantum is actually chosen for.
pub(crate) fn frames(l10n: &Phrases, quantum: Option<u32>, rate: Option<u32>) -> AttrValue {
    let Some(quantum) = quantum else {
        return l10n.text("clock-unknown").into();
    };

    let Some(ms) = latency_ms(quantum, rate) else {
        return AttrValue::from(l10n.msg("clock-frames", &args([("frames", quantum.to_string())])));
    };

    AttrValue::from(l10n.msg(
        "clock-frames-latency",
        &args([("frames", quantum.to_string()), ("ms", ms)]),
    ))
}

pub(crate) fn hz(l10n: &Phrases, rate: Option<u32>) -> AttrValue {
    match rate {
        Some(rate) => AttrValue::from(l10n.msg("clock-hz", &args([("rate", rate.to_string())]))),
        None => l10n.text("clock-unknown").into(),
    }
}

/// The window a negotiated quantum is held to, and the ceiling nothing may
/// pass. Reported as one line because no one of these means much alone.
pub(crate) fn limits(l10n: &Phrases, clock: &GraphClockEvent) -> AttrValue {
    let unknown = || l10n.text("clock-unknown");

    let (Some(min), Some(max)) = (clock.min_quantum, clock.max_quantum) else {
        return unknown().into();
    };

    let (min, max) = (min.to_string(), max.to_string());

    AttrValue::from(match clock.quantum_limit {
        Some(limit) => l10n.msg(
            "clock-limits-value",
            &args([("min", min), ("max", max), ("limit", limit.to_string())]),
        ),
        None => l10n.msg(
            "clock-limits-value-open",
            &args([("min", min), ("max", max)]),
        ),
    })
}

#[derive(Properties, PartialEq)]
pub(crate) struct SizesProps {
    pub(crate) anchor: NodeRef,
    pub(crate) quantum: Option<u32>,
    pub(crate) rate: Option<u32>,
    #[prop_or_default]
    pub(crate) periods: Option<api::graph::Periods>,
    pub(crate) on_pick: Callback<Option<u32>>,
    pub(crate) on_close: Callback<()>,
}

/// The buffer sizes on offer, and a field for one that is not among them.
#[function_component(BufferSizes)]
pub(crate) fn buffer_sizes(props: &SizesProps) -> Html {
    let l10n = use_ctx::<Phrases>();

    let option = |label: AttrValue, ms: Option<String>, active: bool, quantum: Option<u32>| {
        let on_pick = props.on_pick.clone();
        let onclick = Callback::from(move |_: MouseEvent| on_pick.emit(quantum));

        html! {
            <MenuItem {active} pressed={active} {onclick}>
                <span class={class::FILL}>{label}</span>

                if let Some(ms) = ms {
                    // Subordinate to its row, which is itself scaled against the
                    // menu; scaling this down a second step is intentional.
                    <menu-hint>{l10n.msg("clock-latency", &args([("ms", ms)]))}</menu-hint>
                }
            </MenuItem>
        }
    };

    let auto = option(
        l10n.text("clock-auto").into(),
        None,
        props.quantum.is_none(),
        None,
    );

    let sizes = match props.periods {
        Some(periods) => periods.offered(&GraphConfig::CHOICES),
        None => GraphConfig::CHOICES.to_vec(),
    };

    let offered = sizes.into_iter().map(|quantum| {
        option(
            AttrValue::from(l10n.msg("clock-frames", &args([("frames", quantum.to_string())]))),
            latency_ms(quantum, props.rate),
            props.quantum == Some(quantum),
            Some(quantum),
        )
    });

    let on_commit = use_callback(
        (props.on_pick.clone(), props.on_close.clone()),
        move |quantum: u32, (on_pick, on_close)| {
            on_close.emit(());
            on_pick.emit(Some(quantum));
        },
    );

    html! {
        <ContextMenu anchor={props.anchor.clone()} on_close={props.on_close.clone()}>
            <menu-group class={class::CLOCK_OPTIONS}>
                {auto}
                { for offered }
            </menu-group>

            <separator />

            <menu-item class={classes!(class::MENU_FORM, class::CLOCK_OPTION_CUSTOM)}>
                <NumberField<u32>
                    soft=false
                    number={
                        Number::new(props.quantum, GraphConfig::MIN_QUANTUM, GraphConfig::MAX_QUANTUM)
                            .title(l10n.text("clock-custom"))
                            .unit(l10n.text("unit-frames"))
                            .test("clock-size-custom")
                    }
                    {on_commit}
                />
            </menu-item>
        </ContextMenu>
    }
}

pub(crate) enum Msg {
    Changed,
    SetL10n(Phrases),
    ToggleSizes(bool),
    Pick(Option<u32>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) config: GraphConfig,
}

/// The buffer size, in the toolbar.
pub(crate) struct ToolbarClock {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _clock: Listener<()>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    sizes_open: bool,
    anchor: NodeRef,
}

impl Component for ToolbarClock {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        Self {
            global,
            _global_handle,
            _clock,
            l10n,
            _l10n_handle,
            sizes_open: false,
            anchor: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::ToggleSizes(open) => {
                if self.sizes_open == open {
                    return false;
                }

                self.sizes_open = open;
                true
            }
            Msg::Pick(quantum) => {
                self.sizes_open = false;
                let config = ctx.props().config;

                if quantum != config.quantum {
                    if let Some(payload) = (GraphConfig { quantum, ..config }).encode() {
                        self.global
                            .set_config(GraphConfig::KEY, payload, GraphConfig::SCOPE);
                    }
                }

                let clock = self.global.clock().borrow();

                let shared = clock
                    .backend
                    .is_none_or(|kind| kind.capabilities().quantum.is_shared());

                if clock.writable && shared {
                    drop(clock);
                    self.global.force_clock(quantum, config.rate);
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let clock = self.global.clock().borrow();
        let open = self.sizes_open;

        let menu = open.then(|| {
            html! {
                <BufferSizes
                    anchor={self.anchor.clone()}
                    quantum={ctx.props().config.quantum}
                    rate={clock.rate}
                    on_pick={link.callback(Msg::Pick)}
                    on_close={link.callback(|()| Msg::ToggleSizes(false))}
                />
            }
        });

        let running = clock.quantum;

        let title = match (running, clock.rate) {
            (Some(quantum), rate) => AttrValue::from(self.l10n.msg(
                "toolbar-clock-at",
                &args([(
                    "frames",
                    frames(&self.l10n, Some(quantum), rate).to_string(),
                )]),
            )),
            (None, _) => self.l10n.text("toolbar-clock").into(),
        };

        html! {
            <>
                <InlineToggle
                    node_ref={self.anchor.clone()}
                    class={classes!(class::TOOLBAR_GLYPH, class::LABELLED)}
                    test="toolbar-clock"
                    {title}
                    expanded={open}
                    onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!open))}
                >
                    <icon name="clock" />
                    if let Some(quantum) = running {
                        <span class={class::TOOLBAR_QUANTUM}>{quantum.to_string()}</span>
                    }
                </InlineToggle>

                {menu}
            </>
        }
    }
}

#[cfg(test)]
mod tests {
    use api::GraphClockEvent;

    use super::{latency_ms, limits};
    use crate::l10n::Locale;

    #[test]
    fn a_quantum_is_only_a_time_once_the_rate_is_known() {
        assert_eq!(latency_ms(256, Some(48000)).as_deref(), Some("5.33"));
        assert_eq!(latency_ms(1024, Some(44100)).as_deref(), Some("23.22"));
        assert_eq!(latency_ms(256, None), None);
        assert_eq!(latency_ms(256, Some(0)), None);
    }

    /// The settings page only draws this line on a shared graph, which the
    /// browser suite has no backend for, so it is read here.
    #[test]
    fn the_quantum_limits_name_a_hard_limit_only_once_one_is_reported() {
        let l10n = crate::l10n::phrases(Locale::EN_US);

        let mut clock = GraphClockEvent {
            min_quantum: Some(64),
            max_quantum: Some(1024),
            ..GraphClockEvent::default()
        };

        assert_eq!(limits(&l10n, &clock).as_str(), "64 to 1024 frames");

        clock.quantum_limit = Some(8192);

        assert_eq!(
            limits(&l10n, &clock).as_str(),
            "64 to 1024 frames, hard limit 8192"
        );
    }
}
