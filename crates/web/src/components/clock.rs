//! The graph clock: the buffer size in the toolbar, and the vocabulary the
//! settings page describing it is written in.

use api::{GraphClockEvent, GraphConfig};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::NumberField;
use crate::l10n::{L10n, args};
use crate::state::Listener;
use crate::ui::ContextMenu;

/// The latency a quantum amounts to at a rate, to two decimals of a
/// millisecond.
pub(crate) fn latency_ms(quantum: u32, rate: Option<u32>) -> Option<String> {
    let rate = rate.filter(|&rate| rate != 0)?;
    let ms = f64::from(quantum) * 1000.0 / f64::from(rate);
    Some(format!("{ms:.2}"))
}

/// A quantum, with the latency it amounts to at `rate`, which is the number the
/// quantum is actually chosen for.
pub(crate) fn frames(l10n: &L10n, quantum: Option<u32>, rate: Option<u32>) -> AttrValue {
    let Some(quantum) = quantum else {
        return l10n.text("clock-unknown");
    };

    let Some(ms) = latency_ms(quantum, rate) else {
        return AttrValue::from(l10n.msg("clock-frames", &args([("frames", quantum.to_string())])));
    };

    AttrValue::from(l10n.msg(
        "clock-frames-latency",
        &args([("frames", quantum.to_string()), ("ms", ms)]),
    ))
}

pub(crate) fn hz(l10n: &L10n, rate: Option<u32>) -> AttrValue {
    match rate {
        Some(rate) => AttrValue::from(l10n.msg("clock-hz", &args([("rate", rate.to_string())]))),
        None => l10n.text("clock-unknown"),
    }
}

/// The window a negotiated quantum is held to, and the ceiling nothing may
/// pass. Reported as one line because no one of these means much alone.
pub(crate) fn limits(l10n: &L10n, clock: &GraphClockEvent) -> AttrValue {
    let unknown = || l10n.text("clock-unknown");

    let (Some(min), Some(max)) = (clock.min_quantum, clock.max_quantum) else {
        return unknown();
    };

    AttrValue::from(
        l10n.msg(
            "clock-limits-value",
            &args([
                ("min", min.to_string()),
                ("max", max.to_string()),
                (
                    "limit",
                    clock
                        .quantum_limit
                        .map_or_else(|| unknown().to_string(), |l| l.to_string()),
                ),
            ]),
        ),
    )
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
    let l10n = use_context::<L10n>().expect("missing l10n");

    let option = |label: AttrValue, ms: Option<String>, active: bool, quantum: Option<u32>| {
        let on_pick = props.on_pick.clone();
        let onclick = Callback::from(move |_: MouseEvent| on_pick.emit(quantum));

        html! {
            <button
                type="button"
                class={classes!("menu-item", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                <span class="fill">{label}</span>

                if let Some(ms) = ms {
                    <menu-hint>{l10n.msg("clock-latency", &args([("ms", ms)]))}</menu-hint>
                }
            </button>
        }
    };

    let auto = option(l10n.text("clock-auto"), None, props.quantum.is_none(), None);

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

    let on_commit = {
        let on_pick = props.on_pick.clone();
        let on_close = props.on_close.clone();

        Callback::from(move |quantum: u32| {
            on_close.emit(());
            on_pick.emit(Some(quantum));
        })
    };

    html! {
        <ContextMenu anchor={props.anchor.clone()} on_close={props.on_close.clone()}>
            <menu-group class="clock-options">
                {auto}
                { for offered }
            </menu-group>

            <separator />

            <menu-form class="clock-option-custom">
                <NumberField<u32>
                    value={props.quantum}
                    min={GraphConfig::MIN_QUANTUM}
                    max={GraphConfig::MAX_QUANTUM}
                    {on_commit}
                    title={l10n.text("clock-custom")}
                    test="clock-size-custom"
                />
            </menu-form>
        </ContextMenu>
    }
}

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
    ToggleSizes(bool),
    Pick(Option<u32>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) config: GraphConfig,
}

/// The buffer size, in the toolbar.
pub(crate) struct ClockStatus {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _clock: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    sizes_open: bool,
    anchor: NodeRef,
}

impl Component for ClockStatus {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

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
            (None, _) => self.l10n.text("toolbar-clock"),
        };

        html! {
            <>
                <span
                    ref={self.anchor.clone()}
                    class="toolbar-item clickable"
                    {title}
                    aria-haspopup="menu"
                    aria-expanded={open.to_string()}
                    onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!open))}
                >
                    <span class="icon clock" />
                    if let Some(quantum) = running {
                        <span class="toolbar-quantum">{quantum.to_string()}</span>
                    }
                </span>

                {menu}
            </>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::latency_ms;

    #[test]
    fn a_quantum_is_only_a_time_once_the_rate_is_known() {
        assert_eq!(latency_ms(256, Some(48000)).as_deref(), Some("5.33"));
        assert_eq!(latency_ms(1024, Some(44100)).as_deref(), Some("23.22"));
        assert_eq!(latency_ms(256, None), None);
        assert_eq!(latency_ms(256, Some(0)), None);
    }
}
