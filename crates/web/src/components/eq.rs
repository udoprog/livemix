//! The equalizer's editor: what it is made of, and the handles that put every
//! part of it on the analyzer where it can be dragged.

use api::{Insertion, PluginKind, SampleTarget};
use dsp::{ParamDesc, descriptor, eq};

use web_sys::{Element, HtmlElement};
use yew::prelude::*;

use crate::components::plugin_curve::Viewport;
use crate::ctx::link_ctx;
use crate::l10n::{L10n, args};
use crate::param;
use crate::state::Plugin;
use crate::wheel::Notch;

/// One thing an equalizer's editor works on at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    HighPass,
    LowPass,
    Band(usize),
}

impl Section {
    /// The sections an equalizer has right now: its two pass filters, then one
    /// per band it has been given.
    pub(crate) fn all(plugin: &Plugin) -> impl Iterator<Item = Section> {
        [Section::HighPass, Section::LowPass]
            .into_iter()
            .chain((0..bands(plugin)).map(Section::Band))
    }

    /// The toggle that engages this section.
    pub(crate) fn enabled(self) -> usize {
        match self {
            Section::HighPass => eq::HIGHPASS_ENABLED,
            Section::LowPass => eq::LOWPASS_ENABLED,
            Section::Band(index) => eq::band(index, eq::BAND_ENABLED),
        }
    }

    /// Its corner or centre frequency, which is where it sits across the plot.
    pub(crate) fn freq(self) -> usize {
        match self {
            Section::HighPass => eq::HIGHPASS_FREQ,
            Section::LowPass => eq::LOWPASS_FREQ,
            Section::Band(index) => eq::band(index, eq::BAND_FREQ),
        }
    }

    /// Its gain, for a section that has one.
    pub(crate) fn gain(self) -> Option<usize> {
        match self {
            Section::HighPass | Section::LowPass => None,
            Section::Band(index) => Some(eq::band(index, eq::BAND_GAIN)),
        }
    }

    /// How sharp it is. Every section has one, which is why the wheel means the
    /// same thing over every handle.
    pub(crate) fn q(self) -> usize {
        match self {
            Section::HighPass => eq::HIGHPASS_Q,
            Section::LowPass => eq::LOWPASS_Q,
            Section::Band(index) => eq::band(index, eq::BAND_Q),
        }
    }

    /// The controls this section puts on screen, in the order they read in.
    pub(crate) fn params(self) -> Vec<usize> {
        match self {
            Section::HighPass => vec![eq::HIGHPASS_FREQ, eq::HIGHPASS_SLOPE, eq::HIGHPASS_Q],
            Section::LowPass => vec![eq::LOWPASS_FREQ, eq::LOWPASS_SLOPE, eq::LOWPASS_Q],
            Section::Band(index) => vec![
                eq::band(index, eq::BAND_TYPE),
                eq::band(index, eq::BAND_FREQ),
                eq::band(index, eq::BAND_GAIN),
                eq::band(index, eq::BAND_Q),
            ],
        }
    }

    /// What this section is, and where: `Bell at 800 Hz`.
    pub(crate) fn title(self, plugin: &Plugin, l10n: &L10n) -> String {
        let kind = match self {
            Section::HighPass => l10n.text("eq-highpass"),
            Section::LowPass => l10n.text("eq-lowpass"),
            Section::Band(index) => eq::TYPES
                .get(plugin.at(eq::band(index, eq::BAND_TYPE)).round().max(0.0) as usize)
                .copied()
                .map(AttrValue::from)
                .unwrap_or_else(|| l10n.text("eq-band")),
        };

        let freq = self.freq();

        l10n.msg(
            "eq-section-title",
            &args([
                ("kind", kind.to_string()),
                ("freq", param::format_value(param(freq), plugin.at(freq))),
            ]),
        )
    }

    /// The couple of characters that fit inside a handle.
    fn tag(self) -> String {
        match self {
            Section::HighPass => "HP".to_owned(),
            Section::LowPass => "LP".to_owned(),
            Section::Band(index) => (index + 1).to_string(),
        }
    }
}

/// How many bands an equalizer currently has.
pub(crate) fn bands(plugin: &Plugin) -> usize {
    eq::bands(plugin.count_at(eq::BAND_COUNT))
}

/// One of the equalizer's parameters, by descriptor index.
pub(crate) fn param(index: usize) -> &'static ParamDesc {
    descriptor(PluginKind::Eq)
        .param(index)
        // Exempt from the panic ban: proven, not assumed. Every `index` that
        // reaches here is either one of the named constants (< BAND_BASE) or
        // `eq::band(band, field)` for a `band` bounded above by `MAX_BANDS` -
        // `Section::all` only ever builds `0..bands(plugin)`, and the one
        // place a stale, persisted `Section::Band` is read back
        // (`Plugins::section_of`) falls back to `HighPass` once its index no
        // longer fits the plugin's current band count. The descriptor
        // declares `PARAMS` slots, enough for every field of every band up to
        // `MAX_BANDS`, so no reachable index can miss.
        .expect("equalizer parameter index must name a parameter")
}

/// Where a dragged handle has been put.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Move {
    pub(crate) section: Section,
    pub(crate) freq: f32,
    pub(crate) gain: Option<f32>,
}

/// Where a new bell band should be created.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NewBand {
    pub(crate) freq: f32,
    pub(crate) gain: f32,
}

/// How sharp a section has been scrolled to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Resonate {
    pub(crate) section: Section,
    pub(crate) q: f32,
}

/// How far one notch of the wheel moves a Q, in the steps a parameter is
/// positioned in.
const Q_NOTCH: Notch = Notch::new(5);

pub(crate) enum Msg {
    Focus(Section),
    Press(Section, f64, i32, i32),
    Drag(f64, f64),
    Resonance(Section, i32),
    Add(f64, f64),
    SetL10n(L10n),
    Drop,
}

/// A handle being dragged, and where it has got to.
#[derive(Clone, Copy)]
struct Drag {
    section: Section,
    freq: f32,
    gain: Option<f32>,
}

/// The previous handle press, retained across the temporary drag shield so a
/// second press can still be recognized as a double-click.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Press {
    section: Section,
    at: f64,
    x: i32,
    y: i32,
}

const DOUBLE_CLICK_MS: f64 = 500.0;
const DOUBLE_CLICK_DISTANCE: i32 = 5;

fn is_double_click(previous: Press, current: Press) -> bool {
    let elapsed = current.at - previous.at;
    previous.section == current.section
        && (0.0..=DOUBLE_CLICK_MS).contains(&elapsed)
        && current.x.abs_diff(previous.x) <= DOUBLE_CLICK_DISTANCE as u32
        && current.y.abs_diff(previous.y) <= DOUBLE_CLICK_DISTANCE as u32
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) plugin: Plugin,
    pub(crate) rate: f32,
    pub(crate) target: SampleTarget,
    pub(crate) selected: Section,
    pub(crate) onselect: Callback<Section>,
    pub(crate) onmove: Callback<Move>,
    pub(crate) onresonate: Callback<Resonate>,
    pub(crate) ontoggle: Callback<Section>,
    pub(crate) onadd: Callback<NewBand>,
}

/// An equalizer's response over the analyzer of whatever it is inserted on, with
/// a handle for every section.
pub(crate) struct EqPlot {
    drag: Option<Drag>,
    last_press: Option<Press>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
}

impl Component for EqPlot {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        Self {
            drag: None,
            last_press: None,
            l10n,
            _l10n_handle,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Focus(section) => {
                ctx.props().onselect.emit(section);
                false
            }
            Msg::Press(section, at, x, y) => {
                let press = Press { section, at, x, y };

                if self
                    .last_press
                    .is_some_and(|previous| is_double_click(previous, press))
                {
                    self.last_press = None;
                    self.drag = None;
                    ctx.props().ontoggle.emit(section);
                    return true;
                }

                let plugin = &ctx.props().plugin;

                self.last_press = Some(press);
                self.drag = Some(Drag {
                    section,
                    freq: plugin.at(section.freq()),
                    gain: section.gain().map(|index| plugin.at(index)),
                });

                ctx.props().onselect.emit(section);
                true
            }
            Msg::Drag(freq, db) => {
                let Some(drag) = self.drag else {
                    return false;
                };

                let freq = clamp(param(drag.section.freq()), freq as f32);

                let gain = drag
                    .section
                    .gain()
                    .map(|index| clamp(param(index), db as f32));

                if drag.freq == freq && drag.gain == gain {
                    return false;
                }

                self.last_press = None;
                self.drag = Some(Drag { freq, gain, ..drag });

                ctx.props().onmove.emit(Move {
                    section: drag.section,
                    freq,
                    gain,
                });

                true
            }
            Msg::Resonance(section, steps) => {
                let index = section.q();
                let desc = param(index);
                let plugin = &ctx.props().plugin;

                let position = param::position_of(desc, plugin.at(index));
                let q = clamp(desc, param::value_at(desc, position.saturating_add(steps)));

                if q == plugin.at(index) {
                    return false;
                }

                ctx.props().onselect.emit(section);
                ctx.props().onresonate.emit(Resonate { section, q });
                false
            }
            Msg::Add(freq, gain) => {
                let Some(band) = new_band_at(&ctx.props().plugin, freq, gain) else {
                    return false;
                };

                self.drag = None;
                self.last_press = None;
                ctx.props().onadd.emit(band);
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Drop => self.drag.take().is_some(),
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();

        let overlay = {
            let plugin = props.plugin.clone();
            let l10n = self.l10n.clone();
            let selected = props.selected;
            let drag = self.drag;
            let link = ctx.link().clone();

            Callback::from(move |view: Viewport| {
                handles(&plugin, &l10n, &view, selected, drag, &link)
            })
        };

        let class = if props.plugin.enabled {
            "plugin-eq"
        } else {
            "plugin-eq plugin-eq-bypassed"
        };

        html! {
            <div {class}>
                <crate::components::rta::Rta
                    target={Some(props.target)}
                    insertion={Insertion::Unknown}
                    equalizers={vec![props.plugin.clone()]}
                    sample_rate={props.rate}
                    ceiling_db={f64::from(eq::MAX_GAIN_DB)}
                    floor_db={Some(f64::from(-eq::MIN_GAIN_DB))}
                    overlay={Some(overlay)}
                    onplotdoubleclick={ctx.link().callback(
                        |point: crate::components::rta::PlotPoint| Msg::Add(point.freq, point.db)
                    )}
                />
            </div>
        }
    }
}

/// A value as the parameter it belongs to will store it.
fn clamp(param: &ParamDesc, value: f32) -> f32 {
    value.clamp(param.min_f32(), param.max_f32())
}

/// Clamp a backdrop point to the next band's actual parameter ranges.
fn new_band_at(plugin: &Plugin, freq: f64, gain: f64) -> Option<NewBand> {
    let index = bands(plugin);
    (index < eq::MAX_BANDS).then(|| NewBand {
        freq: clamp(param(eq::band(index, eq::BAND_FREQ)), freq as f32),
        gain: clamp(param(eq::band(index, eq::BAND_GAIN)), gain as f32),
    })
}

/// Every section of an equalizer as a handle over the plot.
fn handles(
    plugin: &Plugin,
    l10n: &L10n,
    view: &Viewport,
    selected: Section,
    drag: Option<Drag>,
    link: &yew::html::Scope<EqPlot>,
) -> Html {
    let dots = Section::all(plugin)
        .map(|section| {
            let held = drag.filter(|drag| drag.section == section);

            let freq = match held {
                Some(drag) => drag.freq,
                None => plugin.at(section.freq()),
            };

            let gain = match (held, section.gain()) {
                (Some(drag), _) => drag.gain.unwrap_or(0.0),
                (None, Some(index)) => plugin.at(index),
                (None, None) => 0.0,
            };

            let x = view.x_of(f64::from(freq)) / view.width * 100.0;
            let y = view.y_of(f64::from(gain)) / view.height * 100.0;

            let enabled = plugin.flag(section.enabled());
            let onpointerdown = link.callback(move |e: PointerEvent| {
                if let Some(handle) = e.target_dyn_into::<HtmlElement>() {
                    _ = handle.focus();
                }

                e.prevent_default();

                Msg::Press(section, e.time_stamp(), e.client_x(), e.client_y())
            });
            let onfocus = link.callback(move |_: FocusEvent| Msg::Focus(section));
            let ondblclick = Callback::from(|event: MouseEvent| event.stop_propagation());

            let onwheel = link.batch_callback(move |e: WheelEvent| {
                Some(Msg::Resonance(section, Q_NOTCH.steps(&e)?))
            });

            html! {
                <div
                    class={classes!(
                        "eq-handle",
                        if enabled { "on" } else { "off" },
                        (section == selected).then_some("selected"),
                    )}
                    style={format!("left: {x:.3}%; top: {y:.3}%")}
                    tabindex="0"
                    title={l10n.msg(
                        if enabled { "eq-handle-engaged" } else { "eq-handle-bypassed" },
                        &args([("section", section.title(plugin, l10n))]),
                    )}
                    {onpointerdown}
                    {onfocus}
                    {ondblclick}
                    {onwheel}
                >
                    {section.tag()}
                </div>
            }
        })
        .collect::<Html>();

    let shield = drag.is_some().then(|| {
        let view = *view;

        let onpointermove = link.batch_callback(move |e: PointerEvent| {
            let target = e.target_dyn_into::<Element>()?;
            let rect = target.get_bounding_client_rect();

            if rect.width() <= 0.0 || rect.height() <= 0.0 {
                return None;
            }

            let across = ((f64::from(e.client_x()) - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let down = ((f64::from(e.client_y()) - rect.top()) / rect.height()).clamp(0.0, 1.0);

            Some(Msg::Drag(view.freq_at(across), view.db_at(down)))
        });

        let onpointerup = link.callback(|_: PointerEvent| Msg::Drop);
        let onpointerleave = link.callback(|_: PointerEvent| Msg::Drop);

        html! {
            <div class="eq-handle-shield" {onpointermove} {onpointerup} {onpointerleave} />
        }
    });

    html! {
        <>
            {dots}
            {shield}
        </>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{Insertion, PluginId, PluginKind, Sidechain, Value};
    use dsp::eq;

    use crate::l10n::{L10n, Locale};
    use crate::state::Plugin;

    use super::{Press, Section, bands, is_double_click, new_band_at, param};

    fn plugin() -> Plugin {
        Plugin {
            id: PluginId::new(1),
            kind: PluginKind::Eq,
            insertion: Insertion::PreFader,
            order: 0,
            enabled: true,
            settings: BTreeMap::new(),
            sidechain: Sidechain::NONE,
            output: 0,
            in_chain: true,
            taps: Vec::new(),
        }
    }

    #[test]
    fn an_equalizer_is_its_pass_filters_and_the_bands_it_has() {
        let mut plugin = plugin();

        assert_eq!(bands(&plugin), eq::DEFAULT_BANDS);
        assert_eq!(
            Section::all(&plugin).count(),
            eq::DEFAULT_BANDS + 2,
            "the two pass filters are sections too"
        );

        plugin.settings.insert("bands".to_owned(), Value::i64(0));

        assert_eq!(
            Section::all(&plugin).collect::<Vec<_>>(),
            [Section::HighPass, Section::LowPass],
            "an equalizer with no bands is still two pass filters"
        );
    }

    #[test]
    fn a_section_is_named_by_what_it_does_and_where() {
        let mut plugin = plugin();
        let l10n = L10n::new(Locale::EN_US);

        assert_eq!(
            Section::Band(2).title(&plugin, &l10n),
            "Bell at 2.50 kHz",
            "a band names the shape it is set to"
        );
        assert_eq!(
            Section::LowPass.title(&plugin, &l10n),
            "Low pass at 12.00 kHz"
        );
        assert_eq!(
            Section::HighPass.title(&plugin, &l10n),
            "High pass at 80 Hz"
        );

        plugin
            .settings
            .insert("band[2].type".to_owned(), Value::i64(1));
        plugin
            .settings
            .insert("band[2].freq".to_owned(), Value::f64(120.0));

        assert_eq!(
            Section::Band(2).title(&plugin, &l10n),
            "Low shelf at 120 Hz"
        );
    }

    #[test]
    fn only_a_band_has_a_gain_to_be_dragged_to() {
        assert_eq!(Section::HighPass.gain(), None);
        assert_eq!(Section::LowPass.gain(), None);
        assert_eq!(
            Section::Band(3).gain(),
            Some(eq::band(3, eq::BAND_GAIN)),
            "a band's handle is dragged in two directions"
        );

        assert!(Section::LowPass.params().contains(&eq::LOWPASS_SLOPE));
        assert_eq!(param(eq::LOWPASS_SLOPE).key, "lowpass.slope");

        for section in [Section::HighPass, Section::LowPass, Section::Band(0)] {
            assert!(!section.params().contains(&section.enabled()));
        }
    }

    #[test]
    fn a_double_click_survives_the_drag_shield_between_presses() {
        let first = Press {
            section: Section::Band(2),
            at: 1000.0,
            x: 400,
            y: 250,
        };

        assert!(is_double_click(
            first,
            Press {
                at: 1300.0,
                x: 403,
                y: 248,
                ..first
            }
        ));
        assert!(!is_double_click(
            first,
            Press {
                section: Section::Band(1),
                at: 1300.0,
                ..first
            }
        ));
        assert!(!is_double_click(
            first,
            Press {
                at: 1600.0,
                ..first
            }
        ));
    }

    #[test]
    fn a_backdrop_point_becomes_the_next_bell_band_position() {
        let mut plugin = plugin();

        let band = new_band_at(&plugin, 1500.0, 8.5).unwrap();
        assert_eq!(band.freq, 1500.0);
        assert_eq!(band.gain, 8.5);

        let clamped = new_band_at(&plugin, f64::MAX, f64::MAX).unwrap();
        assert_eq!(
            clamped.freq,
            param(eq::band(eq::DEFAULT_BANDS, eq::BAND_FREQ)).max_f32()
        );
        assert_eq!(
            clamped.gain,
            param(eq::band(eq::DEFAULT_BANDS, eq::BAND_GAIN)).max_f32()
        );

        plugin
            .settings
            .insert("bands".to_owned(), Value::i64(eq::MAX_BANDS as i64));
        assert_eq!(new_band_at(&plugin, 1500.0, 8.5), None);
    }
}
