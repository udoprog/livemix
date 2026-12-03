//! What a take is placed against: no grid, a grid of clock time, or a grid of
//! beats.

use api::TracksConfig;
use sockel::{Align, ClusterProps, Gap, Justify};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{Choice, Number, NumberField, Select};
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::state::{Change, Listener};
use crate::ui::ContextMenu;

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    SetGrid(f64),
    SetTempo(Option<api::Tempo>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) anchor: NodeRef,
    #[prop_or_default]
    pub(crate) at: Option<(f64, f64)>,
    pub(crate) onclose: Callback<()>,
}

pub(crate) struct GridMenu {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _config: Listener<Change<api::ConfigKey>>,
}

impl Component for GridMenu {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let _config = global.on_config(ctx.link().callback(|_| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _config,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => true,
            Msg::SetGrid(grid) => {
                let mut next = self.global.tracks_config();

                next.grid = Some(grid);
                next.tempo = None;
                self.store(next);
                true
            }
            Msg::SetTempo(tempo) => {
                let mut next = self.global.tracks_config();

                if next.tempo == tempo {
                    return false;
                }

                next.tempo = tempo;
                self.store(next);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let config = self.global.tracks_config();

        let current = config.grid();

        let none = html! {
            <>
                <menu-note>{self.l10n.text("tracks-grid-none-hint")}</menu-note>
                <menu-group>
                    <sockel::MenuItem
                        class={classes!((!config.has_grid()).then_some(class::ACTIVE))}
                        testid="grid-off"
                        onclick={link.callback(|_: MouseEvent| Msg::SetGrid(0.0))}
                    >
                        {self.l10n.text("tracks-grid-off")}
                    </sockel::MenuItem>
                </menu-group>
            </>
        };

        let stops = TracksConfig::GRIDS
            .into_iter()
            .map(|grid| Choice::new(grid, grid_label(grid)).key(grid_label(grid)))
            .collect::<Vec<_>>();

        let spacing = (config.has_grid() && config.bar().is_none()).then_some(current);

        let custom = Number::new(spacing, TracksConfig::MIN_GRID, TracksConfig::MAX_GRID)
            .step("0.05")
            .title(self.l10n.text("tracks-grid-custom"))
            .unit(self.l10n.text("unit-seconds"));

        let tempo = config.tempo.unwrap_or_default();
        let musical = config.tempo.is_some();

        let set = |change: fn(&mut api::Tempo, f64)| {
            link.callback(move |value: f64| {
                let mut next = tempo;
                change(&mut next, value);
                Msg::SetTempo(Some(next))
            })
        };

        let set_count = |change: fn(&mut api::Tempo, u32)| {
            link.callback(move |value: u32| {
                let mut next = tempo;
                change(&mut next, value);
                Msg::SetTempo(Some(next))
            })
        };

        let bpm = Number::new(Some(tempo.bpm), api::Tempo::MIN_BPM, api::Tempo::MAX_BPM)
            .label(self.l10n.text("tracks-tempo-bpm"))
            .test("grid-bpm");

        let meter = self.l10n.text("tracks-tempo-meter");

        let beats = Number::new(Some(tempo.beats), 1, api::Tempo::MAX_BEATS)
            .label(meter.clone())
            .test("grid-beats");

        let unit = Number::new(Some(tempo.unit), 1, api::Tempo::MAX_UNIT)
            .label(meter)
            .test("grid-unit");

        html! {
            <ContextMenu
                icon="view-columns"
                prompt={self.l10n.text("tracks-grid")}
                anchor={ctx.props().anchor.clone()}
                at={ctx.props().at}
                on_close={ctx.props().onclose.clone()}
            >
                {none}

                <menu-label>{self.l10n.text("tracks-grid-seconds")}</menu-label>
                <menu-item class={class::MENU_FORM}>
                    <Select<f64>
                        soft=false
                        current={spacing.unwrap_or(0.0)}
                        options={stops}
                        prompt={self.l10n.text("tracks-grid-spacing")}
                        help={self.l10n.text("tracks-grid-spacing-hint")}
                        onchange={link.callback(Msg::SetGrid)}
                        test="grid-spacing"
                        custom={Some(custom)} />
                </menu-item>

                <menu-label>{self.l10n.text("tracks-grid-beats")}</menu-label>
                <menu-group>
                    <sockel::MenuItem
                        class={classes!(musical.then_some(class::ACTIVE))}
                        testid="grid-tempo"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::SetTempo((!musical).then_some(tempo))
                        })}
                    >
                        {self.l10n.text("tracks-tempo-use")}
                    </sockel::MenuItem>
                </menu-group>

                <menu-item class={class::MENU_FORM}>
                    <div class={class::MENU_FIELD}>
                        <span class={class::FORM_HINT}>{self.l10n.text("tracks-tempo-bpm")}</span>
                        <NumberField<f64>
                            soft=false
                            class={class::INPUT_SHORT}
                            number={bpm}
                            on_commit={set(|t, v| t.bpm = v)}
                        />
                    </div>

                    <div class={class::MENU_FIELD}>
                        <span class={class::FORM_HINT}>{self.l10n.text("tracks-tempo-meter")}</span>

                        <div class={ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
                            <NumberField<u32>
                                soft=false
                                class={class::INPUT_NARROW}
                                number={beats}
                                on_commit={set_count(|t, v| t.beats = v)}
                            />
                            <span class={class::TRACKS_TEMPO_OVER}>{"/"}</span>
                            <NumberField<u32>
                                soft=false
                                class={class::INPUT_NARROW}
                                number={unit}
                                on_commit={set_count(|t, v| t.unit = v)}
                            />
                        </div>
                    </div>
                </menu-item>
            </ContextMenu>
        }
    }
}

impl GridMenu {
    fn store(&self, next: TracksConfig) {
        if let Some(payload) = next.encode() {
            self.global
                .set_config(TracksConfig::KEY, payload, TracksConfig::SCOPE);
        }
    }
}

/// How far apart the grid's lines are, said in whichever unit reads.
pub(crate) fn grid_label(grid: f64) -> String {
    if grid >= 1.0 {
        format!("{grid:.0}s")
    } else {
        format!("{:.0}ms", grid * 1000.0)
    }
}
