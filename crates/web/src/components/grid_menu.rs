//! What a take is placed against: no grid, a grid of clock time, or a grid of
//! beats.

use api::TracksConfig;
use yew::prelude::*;

use crate::Global;
use crate::components::{Choice, Select};
use crate::l10n::L10n;
use crate::state::{Change, Listener};
use crate::ui::ContextMenu;

pub(crate) enum Msg {
    SetL10n(L10n),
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
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _config: Listener<Change<api::ConfigKey>>,
}

impl Component for GridMenu {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect("missing global");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect("missing l10n");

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
                    <button
                        type="button"
                        class={classes!("menu-item", (!config.has_grid()).then_some("active"))}
                        data-test="grid-off"
                        onclick={link.callback(|_: MouseEvent| Msg::SetGrid(0.0))}
                    >
                        {self.l10n.text("tracks-grid-off")}
                    </button>
                </menu-group>
            </>
        };

        let stops = TracksConfig::GRIDS
            .into_iter()
            .map(|grid| Choice::new(grid, grid_label(grid)).key(grid_label(grid)))
            .collect::<Vec<_>>();

        let spacing = (config.has_grid() && config.bar().is_none()).then_some(current);

        let custom = {
            let link = link.clone();
            let title = self.l10n.text("tracks-grid-custom");

            Callback::from(move |close: Callback<()>| {
                let link = link.clone();

                let commit = Callback::from(move |e: Event| {
                    let input: web_sys::HtmlInputElement = e.target_unchecked_into();

                    let Ok(grid) = input.value().trim().parse::<f64>() else {
                        return;
                    };

                    if !(TracksConfig::MIN_GRID..=TracksConfig::MAX_GRID).contains(&grid) {
                        return;
                    }

                    close.emit(());
                    link.send_message(Msg::SetGrid(grid));
                });

                html! {
                    <input
                        type="number"
                        class="input-text"
                        data-test="grid-spacing-custom"
                        min={TracksConfig::MIN_GRID.to_string()}
                        max={TracksConfig::MAX_GRID.to_string()}
                        step="0.05"
                        value={format!("{current}")}
                        title={title.clone()}
                        onchange={commit}
                    />
                }
            })
        };

        let tempo = config.tempo.unwrap_or_default();
        let musical = config.tempo.is_some();

        let set = |change: fn(&mut api::Tempo, f64)| {
            link.batch_callback(move |e: InputEvent| {
                let input = e.target_dyn_into::<web_sys::HtmlInputElement>()?;
                let value = input.value().parse::<f64>().ok()?;

                let mut next = tempo;
                change(&mut next, value);
                Some(Msg::SetTempo(Some(next)))
            })
        };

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
                <menu-form>
                    <Select<f64>
                        current={spacing.unwrap_or(0.0)}
                        options={stops}
                        prompt={self.l10n.text("tracks-grid-spacing")}
                        help={self.l10n.text("tracks-grid-spacing-hint")}
                        onchange={link.callback(Msg::SetGrid)}
                        test="grid-spacing"
                        extra={custom} />
                </menu-form>

                <menu-label>{self.l10n.text("tracks-grid-beats")}</menu-label>
                <menu-group>
                    <button
                        type="button"
                        class={classes!("menu-item", musical.then_some("active"))}
                        data-test="grid-tempo"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::SetTempo((!musical).then_some(tempo))
                        })}
                    >
                        {self.l10n.text("tracks-tempo-use")}
                    </button>
                </menu-group>

                <menu-form>
                    <label class="menu-field">
                        <span class="form-hint">{self.l10n.text("tracks-tempo-bpm")}</span>
                        <input
                            type="number"
                            class="input-text input-short"
                            data-test="grid-bpm"
                            min={api::Tempo::MIN_BPM.to_string()}
                            max={api::Tempo::MAX_BPM.to_string()}
                            value={format!("{:.0}", tempo.bpm)}
                            oninput={set(|t, v| t.bpm = v)}
                        />
                    </label>

                    <label class="menu-field">
                        <span class="form-hint">{self.l10n.text("tracks-tempo-meter")}</span>

                        <span class="tracks-tempo-meter">
                            <input
                                type="number"
                                class="input-text input-narrow"
                                data-test="grid-beats"
                                min="1"
                                max={api::Tempo::MAX_BEATS.to_string()}
                                value={tempo.beats.to_string()}
                                oninput={set(|t, v| t.beats = v.max(1.0) as u32)}
                            />
                            <span class="tracks-tempo-over">{"/"}</span>
                            <input
                                type="number"
                                class="input-text input-narrow"
                                data-test="grid-unit"
                                min="1"
                                max="32"
                                value={tempo.unit.to_string()}
                                oninput={set(|t, v| t.unit = v.max(1.0) as u32)}
                            />
                        </span>
                    </label>
                </menu-form>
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
fn grid_label(grid: f64) -> String {
    if grid >= 1.0 {
        format!("{grid:.0}s")
    } else {
        format!("{:.0}ms", grid * 1000.0)
    }
}
