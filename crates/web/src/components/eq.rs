//! The equalizer's editor: what it is made of, and the handles that put every
//! part of it on the analyzer where it can be dragged.
//!
//! An equalizer has more parameters than fit on a panel at once, and all but a
//! handful of them belong to one band or another. The editor therefore works on
//! one section at a time, a pass filter or a band, and the plot is how a
//! section is chosen: every one of them is a handle sitting at the frequency and
//! gain it is set to, so what there is to edit and where it is doing something
//! are the same picture.

use api::{Insertion, PluginKind, SampleTarget};
use dsp::{ParamDesc, descriptor, eq};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::{Element, HtmlElement};
use yew::prelude::*;

use crate::components::plugin_curve::Viewport;
use crate::l10n::{L10n, args};
use crate::param;
use crate::state::Plugin;
use crate::wheel::Notch;

/// One thing an equalizer's editor works on at a time.
///
/// The two pass filters are sections like any band: they have a corner
/// frequency, they are engaged and bypassed, and they sit somewhere on the
/// spectrum, which is why the editor does not hold them apart from the bands.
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
    ///
    /// A pass filter has none: it removes what is past its corner rather than
    /// turning it up or down, so its handle rides the unity line.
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
    ///
    /// Its enable toggle is not among them: whether a section is in circuit is a
    /// property of the section rather than a value of it, and it belongs beside
    /// the section's name.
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
    ///
    /// A band names the shape it is set to rather than the slot it occupies.
    /// Which slot holds which band is how they are stored; what it is doing to
    /// the sound is what is being edited.
    pub(crate) fn title(self, plugin: &Plugin, l10n: &L10n) -> String {
        // A band's shape is named by the descriptor, which is the same table the
        // audio engine works from: a term of art rather than a phrase, and the
        // one thing here that is not translated.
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
    eq::bands(plugin.at(eq::BAND_COUNT))
}

/// One of the equalizer's parameters, by descriptor index.
///
/// Every index passed here comes from the descriptor's own constants, so a
/// missing one would mean the table and the constants naming it had come apart.
pub(crate) fn param(index: usize) -> &'static ParamDesc {
    descriptor(PluginKind::Eq)
        .param(index)
        .expect("equalizer parameter index must name a parameter")
}

/// Where a dragged handle has been put.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Move {
    pub(crate) section: Section,
    pub(crate) freq: f32,
    /// The gain it was dragged to, for a section that has one.
    pub(crate) gain: Option<f32>,
}

/// Where a new bell band should be created.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NewBand {
    pub(crate) freq: f32,
    pub(crate) gain: f32,
}

/// How sharp a section has been scrolled to.
///
/// Its own gesture rather than part of [`Move`], because it is its own question:
/// a handle is *dragged* to where the band sits and *scrolled* to how wide it
/// is, which is the third dimension of a bell and the one a plot two axes wide
/// has nowhere to put. It had to be dialled in the panel underneath, which is
/// the one value being worked on that the picture could not take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Resonate {
    pub(crate) section: Section,
    pub(crate) q: f32,
}

/// How far one notch of the wheel moves a Q, in the steps a parameter is
/// positioned in.
///
/// The same notch a plugin's parameter takes everywhere else, so the gesture
/// goes the same distance whether the band is worked from the plot or from the
/// panel under it; see [`Notch`].
const Q_NOTCH: Notch = Notch::new(5);

pub(crate) enum Msg {
    /// Keyboard focus moved to a handle.
    Focus(Section),
    /// A handle was pressed, either beginning a drag or completing a
    /// component-recognized double-click.
    Press(Section, f64, i32, i32),
    /// The pointer moved while a handle was held, onto a frequency and a level.
    Drag(f64, f64),
    /// The wheel turned over a handle, by so many steps of its Q.
    ///
    /// A movement rather than a value, because where the Q *is* is read from the
    /// model here — the same reason every other wheel in the application carries
    /// steps.
    Resonance(Section, i32),
    /// The plot backdrop was double-clicked at a frequency and level.
    Add(f64, f64),
    SetL10n(L10n),
    /// The handle was let go, or the pointer left the plot with it.
    Drop,
}

/// A handle being dragged, and where it has got to.
///
/// Kept here as well as sent to the server so a dragged handle follows the
/// pointer without waiting to be told where it is; the values are clamped the
/// same way the server clamps them, so the two never disagree about the result.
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
    /// The graph's sample rate, which the response is designed for.
    pub(crate) rate: f32,
    /// Whose spectrum the response is laid over: this equalizer's own output,
    /// which is the only signal its curve has actually been applied to.
    pub(crate) target: SampleTarget,
    /// The section whose controls the editor is showing.
    pub(crate) selected: Section,
    pub(crate) onselect: Callback<Section>,
    pub(crate) onmove: Callback<Move>,
    pub(crate) onresonate: Callback<Resonate>,
    pub(crate) ontoggle: Callback<Section>,
    pub(crate) onadd: Callback<NewBand>,
}

/// An equalizer's response over the analyzer of whatever it is inserted on, with
/// a handle for every section.
///
/// The response remains visible while spectrum data is unavailable, so a band
/// can still be dialled in before the first analyzer frame arrives.
pub(crate) struct EqPlot {
    drag: Option<Drag>,
    last_press: Option<Press>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
}

impl Component for EqPlot {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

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

                // Whatever the plot shows can be dragged to: the level under the
                // pointer is the level the band is set to, right down to the
                // bottom of the axis. Only what the parameter itself cannot hold
                // is taken off.
                let gain = drag
                    .section
                    .gain()
                    .map(|index| clamp(param(index), db as f32));

                if drag.freq == freq && drag.gain == gain {
                    return false;
                }

                // A press which became a drag must not combine with the next
                // click into an accidental toggle.
                self.last_press = None;
                self.drag = Some(Drag { freq, gain, ..drag });

                ctx.props().onmove.emit(Move {
                    section: drag.section,
                    freq,
                    gain,
                });

                true
            }
            // Resolved against the model's own Q rather than against a value the
            // press carried: the wheel is a movement from wherever the band is,
            // and only the model knows that.
            Msg::Resonance(section, steps) => {
                let index = section.q();
                let desc = param(index);
                let plugin = &ctx.props().plugin;

                let position = param::position_of(desc, plugin.at(index));
                let q = clamp(desc, param::value_at(desc, position.saturating_add(steps)));

                if q == plugin.at(index) {
                    return false;
                }

                // The section being worked on follows the hand, exactly as it
                // does for a press: a band whose width is being set is the band
                // whose controls should be under the plot.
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
                    // The target is this equalizer itself (see [`Props::target`]),
                    // and a plugin has one output, so there is no point to
                    // choose between. `SampleTarget::tap` is what both ends of
                    // the wire agree that resolves to.
                    insertion={Insertion::Unknown}
                    equalizers={vec![props.plugin.clone()]}
                    sample_rate={props.rate}
                    // The plot covers the whole of the gain a band can be
                    // dialled to and no more, so every value a handle can be
                    // dragged to is somewhere on it and none of the height goes
                    // to gains it cannot reach. Symmetric, because the range is:
                    // a cut is drawn as far from unity as the boost that matches
                    // it. The spectrum behind keeps its own range; see the
                    // analyzer's `floor_db`.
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
    value.clamp(param.min, param.max)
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
///
/// The handles are HTML rather than SVG deliberately: the plot is stretched to
/// whatever shape its panel has (`preserveAspectRatio="none"`), which would
/// squash a circle drawn inside it into an ellipse. The axis labels are overlaid
/// for the same reason.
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
            // A handle being dragged is drawn where the pointer has put it,
            // rather than where the last broadcast said it was.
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
                // Preventing the native pointer action also prevents its focus
                // behavior, so focus the handle explicitly before doing so.
                if let Some(handle) = e.target_dyn_into::<HtmlElement>() {
                    _ = handle.focus();
                }

                // Otherwise the browser starts a selection or a native drag out
                // of the gesture.
                e.prevent_default();

                Msg::Press(section, e.time_stamp(), e.client_x(), e.client_y())
            });
            let onfocus = link.callback(move |_: FocusEvent| Msg::Focus(section));
            let ondblclick = Callback::from(|event: MouseEvent| event.stop_propagation());

            // **The third dimension of a band, on the gesture that has nowhere
            // else to go.** A handle is dragged across frequency and up and down
            // gain, which is both axes the plot has; how sharp it is had to be
            // dialled in the panel underneath. `Notch` consumes the event
            // whenever it answers it, so the panel behind does not scroll out
            // from under the hand setting it.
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

    // While a handle is held, one surface over the whole plot takes the pointer.
    // The gesture then continues wherever it goes, and cannot be interrupted by
    // whatever it happens to pass over on the way.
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

        // A pass filter's slope is among its controls; that it was not is the
        // reason a low-pass could only ever be 12 dB/octave.
        assert!(Section::LowPass.params().contains(&eq::LOWPASS_SLOPE));
        assert_eq!(param(eq::LOWPASS_SLOPE).key, "lowpass.slope");

        // A section never offers its own enable toggle as a control.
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
            param(eq::band(eq::DEFAULT_BANDS, eq::BAND_FREQ)).max
        );
        assert_eq!(
            clamped.gain,
            param(eq::band(eq::DEFAULT_BANDS, eq::BAND_GAIN)).max
        );

        plugin
            .settings
            .insert("bands".to_owned(), Value::i64(eq::MAX_BANDS as i64));
        assert_eq!(new_band_at(&plugin, 1500.0, 8.5), None);
    }
}
