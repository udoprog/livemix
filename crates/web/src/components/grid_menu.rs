//! What a take is placed against: no grid, a grid of clock time, or a grid of
//! beats.
//!
//! **One menu, two ways in.** It was the tracks window's own — a method on
//! `Tracks`, put up by the grid button in its head — and it is a component now
//! because the *readout* asks for it too: a right-click on the clock is where a
//! hand already is when the question comes up, and the clock stands in the
//! toolbar as well as in the tracks window. A second spelling of it would be two
//! menus that could come to word the same setting differently.
//!
//! It reads and writes `api::TracksConfig` directly rather than being handed the
//! settings, for the reason every other component here does: the model is
//! context, and a menu that took its answers as props would be one whose host
//! has to watch a config row on its behalf.

use api::TracksConfig;
use yew::prelude::*;

use crate::Global;
use crate::components::{Choice, Select};
use crate::l10n::L10n;
use crate::state::{Change, Listener};
use crate::ui::ContextMenu;

pub(crate) enum Msg {
    SetL10n(L10n),
    /// A setting this menu draws landed. Every answer here is a stored row, so
    /// nothing moves until the write comes back.
    Changed,
    /// How far apart the lines are, in seconds. Zero is *no grid*, which is a
    /// choice rather than an absence.
    SetGrid(f64),
    /// A grid of beats, or `None` to give it up and go back to clock time.
    SetTempo(Option<api::Tempo>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The button this hangs off, for a menu opened by pressing one.
    #[prop_or_default]
    pub(crate) anchor: NodeRef,
    /// Where the pointer was, for a menu asked for by right-clicking a reading.
    /// Takes precedence over [`Props::anchor`]; see [`ContextMenu`]'s own `at`.
    #[prop_or_default]
    pub(crate) at: Option<(f64, f64)>,
    /// Put it away, which is the host's to do: what holds a menu open is the
    /// host's state, since the host is what put it up.
    pub(crate) onclose: Callback<()>,
}

pub(crate) struct GridMenu {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Held only so it outlives the registration: every answer in this menu is a
    /// stored row, so what redraws it is that row coming back.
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

                // **A spacing gives the tempo up.** A grid is one set of lines,
                // and two answers to how far apart they are is a grid that has
                // to be asked twice; see `api::TracksConfig::tempo`.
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

        // **Three sections, because there are three answers.** No grid, a grid
        // of clock time, and a grid of beats — and they are not variations of
        // one setting, they are different things to place against. Run together
        // as one list, a row of spacings and a row of number fields read as one
        // form with no idea which half is in force.
        //
        // The same shape the strip picker uses for inputs, outputs and buses:
        // a heading, then what is under it; see `Tracks::picker`.
        let none = html! {
            <>
                <span class="form-hint">{self.l10n.text("tracks-grid-none-hint")}</span>
                <div class="menu-list">
                    // A choice rather than an absence: a timeline with no lines
                    // is an ordinary way to work, since you land on the playhead
                    // and on other takes instead.
                    <button
                        type="button"
                        class={classes!("menu-option", (!config.has_grid()).then_some("active"))}
                        data-test="grid-off"
                        onclick={link.callback(|_: MouseEvent| Msg::SetGrid(0.0))}
                    >
                        {self.l10n.text("tracks-grid-off")}
                    </button>
                </div>
            </>
        };

        // **The spacings are behind one button showing the answer**, which is
        // what every other closed choice in the application is
        // (`components::Select`). They were a run of six, and a run of buttons
        // is a column of which all but one are always wrong — here inside a menu
        // that is already several sections tall, so the one question anybody
        // opens it for was the longest thing in it.
        //
        // A `Select<f64>` rather than `NumberSelect`, which is this filled in
        // for a *count*: a spacing is read in seconds or milliseconds depending
        // on which side of a second it falls, and what it is held to is the
        // ruler's business rather than a plain integer range.
        let stops = TracksConfig::GRIDS
            .into_iter()
            .map(|grid| Choice::new(grid, grid_label(grid)).key(grid_label(grid)))
            .collect::<Vec<_>>();

        // What the button reads. Whichever stop is in force, or the typed number
        // when it is none of them — and nothing at all while the grid is off or
        // musical, since the answer then is in another section and a button
        // naming a spacing that is not being used is a second answer on screen.
        let spacing = (config.has_grid() && config.bar().is_none()).then_some(current);

        // The field for a spacing none of the stops names, in the menu under
        // them. Three quarters of a second is an ordinary thing to place against
        // and was simply unreachable, which makes a run of stops a setting that
        // only works for the material somebody happened to think of.
        //
        // `Select`'s own `extra`, so committing what was typed puts the menu
        // away exactly as picking a stop does. It was a form row *outside* the
        // list, where nothing marked it as the answer and what was in force had
        // to be read off which stop was lit.
        let custom = {
            let link = link.clone();
            let title = self.l10n.text("tracks-grid-custom");

            Callback::from(move |close: Callback<()>| {
                let link = link.clone();

                // `onchange` rather than `oninput`, as `NumberSelect`'s is: a
                // number is only a number once it is finished, and every
                // keystroke of `0.75` is a grid on the way past.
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

        // **A grid of beats, which is a different question about the same
        // lines.** Even seconds say where things are; beats say where they
        // *belong*, and a take placed against a bar line is placed musically
        // rather than to the clock.
        //
        // It overrides the spacings above rather than sitting beside them: a
        // grid is one set of lines, and two answers to how far apart they are is
        // a grid that has to be asked twice. Pressing a spacing gives the tempo
        // up, and pressing this takes it back.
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

                <span class="form-hint">{self.l10n.text("tracks-grid-seconds")}</span>
                <div class="menu-form">
                    <Select<f64>
                        current={spacing.unwrap_or(0.0)}
                        options={stops}
                        prompt={self.l10n.text("tracks-grid-spacing")}
                        help={self.l10n.text("tracks-grid-spacing-hint")}
                        onchange={link.callback(Msg::SetGrid)}
                        test="grid-spacing"
                        extra={custom} />
                </div>

                <span class="form-hint">{self.l10n.text("tracks-grid-beats")}</span>
                <div class="menu-list">
                    // Turning it on is a press like every other answer here, so
                    // it reads as one of them rather than as a switch beside
                    // them. What it *is* — how fast, and how many of what — is
                    // the row beneath, which is a form and is drawn as one.
                    <button
                        type="button"
                        class={classes!("menu-option", musical.then_some("active"))}
                        data-test="grid-tempo"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::SetTempo((!musical).then_some(tempo))
                        })}
                    >
                        {self.l10n.text("tracks-tempo-use")}
                    </button>
                </div>

                <div class="menu-form">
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

                    // The signature, read as it is written: how many of what.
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
                </div>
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
///
/// Whole seconds as seconds and anything under one as a fraction of a second,
/// which is how the numbers are actually said out loud — a quarter-second grid
/// is "two fifty", not "nought point two five".
///
/// One function because the same string is the label on the answer *and* the
/// name a browser test presses it by (`Choice::key`), and two spellings of a
/// grid spacing would be a stop the test cannot find the day either moves.
fn grid_label(grid: f64) -> String {
    if grid >= 1.0 {
        format!("{grid:.0}s")
    } else {
        format!("{:.0}ms", grid * 1000.0)
    }
}
