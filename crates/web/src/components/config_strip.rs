//! The mixer's configuration strip: settings worth reaching from the mixer
//! itself, standing in one row above the strips.

use sockel::{Align, ClusterProps, Gap, Justify};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::Toggle;
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};

pub(crate) enum Msg {
    Changed,
    SetGlobal(Global),
    SetL10n(Phrases),
    SetActive(String, bool),
}

/// **One switch per enabled latency device**, the same compensation
/// selection as Settings > Latency and the tray menu. Draws nothing while
/// there is nothing to switch.
pub(crate) struct ConfigStrip {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _clock: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
}

impl Component for ConfigStrip {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();
        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));
        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));
        let _clock = global.on_clock(link.callback(|()| Msg::Changed));
        let _config = global.on_config(link.callback(|_| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _clock,
            _config,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetActive(device, active) => {
                self.global
                    .update_latency_config(|config| config.set_active(&device, active));
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let devices = self
            .global
            .latency_devices()
            .into_iter()
            .filter(|device| device.enabled)
            .collect::<Vec<_>>();

        if devices.is_empty() {
            return Html::default();
        }

        let link = ctx.link();

        let switches = devices.into_iter().map(|device| {
            let active = device.active;
            let name = device.name.clone();
            let title = self.l10n.msg(
                "latency-device-use",
                &args([("device", device.description.clone())]),
            );

            html! {
                <Toggle
                    key={device.name.clone()}
                    class={classes!(class::PACKED, class::CONFIG_STRIP_SWITCH)}
                    {active}
                    pressed={active}
                    test="config-strip-latency-device"
                    {title}
                    onclick={link.callback(move |_: MouseEvent| Msg::SetActive(name.clone(), !active))}
                >
                    <icon name={if active { "check-circle" } else { "no-symbol" }} class={class::TOGGLE_GLYPH} aria-hidden="true" />
                    <span class={class::CONFIG_STRIP_NAME}>{device.description}</span>
                </Toggle>
            }
        });

        html! {
            <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::CONFIG_STRIP)} data-test="config-strip">
                <span class={class::CONFIG_STRIP_LABEL}>
                    <icon name="clock" class={class::CONFIG_STRIP_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text("config-strip-latency")}</span>
                </span>
                {for switches}
            </div>
        }
    }
}
