//! A knob that is turned rather than slid.
//!
//! Trim and balance are both a single value either side of a detent, read at a
//! glance far more often than they are set. A rotary says that in the space of
//! its own diameter. The angle *is* the value, and there is nothing to lay out
//! horizontally, which is what lets the two of them sit side by side on a strip
//! narrow enough to fit forty of on a screen.
//!
//! What it does *not* do is show its value all the time. A number under every
//! knob is a row of digits nobody reads until they are already turning it, so
//! the value appears where the attention is: over the knob while it is being
//! turned, and in the hover title otherwise.

use wasm_bindgen::UnwrapThrowExt;
use web_sys::Element;
use yew::prelude::*;

use crate::components::ControlAddress;
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{L10n, args};
use crate::param;
use crate::ui::SizeWatch;
use crate::wheel::Notch;

/// How far the pointer travels to sweep a knob from one end of its range to the
/// other. Roughly a strip's height, so a full sweep is one comfortable drag.
const TRAVEL_PX: f64 = 180.0;

/// How much of the box a filling knob's dial takes, and the bounds it is held
/// between.
///
/// Short of the whole because the label stands under it and the bubble over it,
/// and because a dial that reached the edges of its cell would read as a cell
/// with a circle painted on it rather than as a knob standing in one.
const DIAL_OF_BOX: f64 = 0.68;
const DIAL_MIN: f64 = 16.0;
const DIAL_MAX: f64 = 220.0;

/// How finely the dial follows the box, in pixels.
///
/// The same discipline the fader is drawn under and for the same reason: an
/// observer reports every frame a window edge is being dragged, and a dial two
/// pixels different is the same dial. See [`crate::components::Slider`].
const DIAL_STEP: f64 = 2.0;

/// The arc the indicator sweeps, centred on straight up. The gap at the bottom
/// is what makes the ends of the travel legible as ends.
const SWEEP_DEG: f64 = 270.0;

/// Where a value stops being reported as comfortable, as a fraction of the
/// knob's travel away from its detent.
const WARN: f32 = 0.6;

/// Where it starts being reported as extreme. See [`WARN`].
const HOT: f32 = 0.85;

/// How a knob's position reads out.
///
/// The knob owns the formatting because it owns the position: what the caller
/// holds is a gain or a balance, and the knob is the only thing that knows
/// which integer step the pointer has landed on.
/// The two beyond trim and balance are what a control surface asks for: a fader
/// and a plugin parameter are both turnable once a knob is what is drawn for
/// them, and each already has one right answer about how it reads. Deferring to
/// [`gain::to_db`] and [`crate::param::format_value`] rather than restating
/// either is what keeps a knob and the slider it stands in for saying the same
/// thing about the same value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Readout {
    /// Tenths of a decibel, signed, because a trim is a correction: `+3.0 dB`.
    TrimDb,
    /// A balance: `C` at the detent, `L20` or `R35` either side of it.
    Balance,
    /// A fader, in the thousand steps [`gain::FADER_STEPS`] lays out.
    Gain,
    /// One plugin parameter, in whatever unit its descriptor carries.
    Param(&'static dsp::ParamDesc),
}

impl Readout {
    fn text(self, knob: i32) -> String {
        match self {
            Readout::TrimDb => format!("{} dB", gain::to_trim_db(knob)),
            Readout::Balance => gain::to_balance_label(knob).to_string(),
            // Exactly what the strip prints under its own fader, `to_db`
            // carrying both the precision and the `-∞` at the floor.
            Readout::Gain => format!(
                "{} dB",
                gain::to_db(gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS))
            ),
            // Through `value_at` rather than straight to `from_slider`, so a
            // parameter counted in whole things reads as the thing it is on
            // rather than as a thousandth of its travel.
            Readout::Param(desc) => param::format_value(desc, param::value_at(desc, knob)),
        }
    }
}

/// A gesture in progress, and where it started from.
#[derive(Clone, Copy)]
struct Drag {
    /// Which pointer, so a second one landing on the knob is ignored rather
    /// than fighting the first for it.
    pointer: i32,
    origin: f64,
    from: i32,
}

pub(crate) enum Msg {
    Down(PointerEvent),
    Move(PointerEvent),
    Up(PointerEvent),
    Set(i32),
    /// Back to the detent, which is what a double-click means on every knob
    /// that has one.
    Reset,
    SetL10n(L10n),
    /// The box this is filling, as the observer measured it. Only a knob asked
    /// to fill one is watching; see [`Props::fill`].
    Resize(f64, f64),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The position the server holds, in the knob's own integer steps.
    pub(crate) value: i32,
    pub(crate) min: i32,
    pub(crate) max: i32,
    /// The position a double-click returns to, and the one the knob reads as
    /// neutral when it colours itself.
    #[prop_or_default]
    pub(crate) detent: i32,
    /// The few characters printed under the dial.
    pub(crate) label: AttrValue,
    /// What the knob is, named in front of its value in the hover title.
    pub(crate) name: AttrValue,
    pub(crate) readout: Readout,
    /// How far one notch of the wheel turns it. Shift is the fine pass over the
    /// same travel, here as on the drag; see [`Notch`].
    #[prop_or(1)]
    pub(crate) step: i32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// Whether this knob takes the box it is in rather than the size a knob is
    /// drawn at on a strip.
    ///
    /// **The caller decides, because only the caller knows.** A knob is artwork:
    /// on a strip two of them share the width of a 64px channel and a dial at a
    /// control's height would push the fader down, and in a lane's head one
    /// stands beside a run of buttons — both of those are boxes sized by the
    /// knob, so a knob that measured one and grew into it would be measuring its
    /// own answer coming back. A surface cell is the other kind: a size somebody
    /// chose on purpose, with a knob sitting in the middle of it. It is the same
    /// split `.control-fader` makes for the fader, said here because a square has
    /// no way to say it in CSS — fitting one to a box is `min(width, height)`,
    /// and that is the one thing a stylesheet cannot work out.
    #[prop_or_default]
    pub(crate) fill: bool,
    /// Which control this knob is, so a right-click on it can be resolved by the
    /// one delegated handler. See [`crate::components::Block`] for the argument.
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    /// Fired with the position the knob has been turned to.
    #[prop_or_default]
    pub(crate) onchange: Callback<i32>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

pub(crate) struct Rotary {
    /// The position under the hand. The knob answers to the pointer first and
    /// to the server second; see [`Knob`].
    knob: Knob<i32>,
    drag: Option<Drag>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    node: NodeRef,
    /// Only a knob asked to fill its box holds one of these; see [`Props::fill`].
    size: SizeWatch,
    /// How big the dial is drawn, in pixels, once a box has been measured. The
    /// stylesheet's own `--rotary-size` stands until then and for good on a knob
    /// that is not filling anything.
    dial: Option<f64>,
}

impl Component for Rotary {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            knob: Knob::new(ctx.props().value),
            drag: None,
            l10n,
            _l10n_handle,
            node: NodeRef::default(),
            size: SizeWatch::new(),
            dial: None,
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if !ctx.props().fill {
            return;
        }

        self.size
            .watch(&self.node, ctx.link().callback(|(w, h)| Msg::Resize(w, h)));
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.size.disconnect();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Down(event) => {
                if ctx.props().disabled {
                    return false;
                }

                // The gesture follows the pointer wherever it goes, including
                // off the knob and out of the window: a knob is small and a
                // full sweep of one is not.
                if let Some(element) = event.target_dyn_into::<Element>() {
                    _ = element.set_pointer_capture(event.pointer_id());
                }

                // Otherwise the press begins a text selection or a native drag
                // of whatever it landed on.
                event.prevent_default();

                self.drag = Some(Drag {
                    pointer: event.pointer_id(),
                    origin: f64::from(event.client_y()),
                    from: self.knob.get(),
                });

                true
            }
            Msg::Move(event) => {
                let Some(drag) = self.drag.filter(|d| d.pointer == event.pointer_id()) else {
                    return false;
                };

                let props = ctx.props();
                let span = f64::from(props.max - props.min);

                // Up is more, which is the way every knob on a console turns.
                // Shift is the fine pass over the same travel.
                let travel = if event.shift_key() {
                    TRAVEL_PX * 4.0
                } else {
                    TRAVEL_PX
                };

                let moved = (drag.origin - f64::from(event.client_y())) / travel * span;
                let value = drag.from.saturating_add(moved.round() as i32);

                self.set(ctx, value)
            }
            Msg::Up(event) => {
                if self.drag.is_none_or(|d| d.pointer != event.pointer_id()) {
                    return false;
                }

                self.drag = None;
                true
            }
            Msg::Set(value) => {
                if ctx.props().disabled {
                    return false;
                }

                self.set(ctx, value)
            }
            Msg::Reset => {
                if ctx.props().disabled {
                    return false;
                }

                // A double-click delivers a press first, which has already
                // taken the knob for a drag that never happened.
                self.drag = None;
                self.set(ctx, ctx.props().detent)
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            // **The dial is compared, not the box.** An observer reports every
            // frame a window edge is being dragged, and a surface is a grid of
            // these; a dial a pixel different is the same dial. Same discipline
            // as the fader's, and the same reason.
            Msg::Resize(width, height) => {
                let dial = dial_of(width, height);

                if self.dial == Some(dial) {
                    return false;
                }

                self.dial = Some(dial);
                true
            }
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let moved = self.knob.offer(ctx.props().value);

        moved || ctx.props().disabled != old.disabled || ctx.props().class != old.class
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let value = self.knob.get();
        let readout = props.readout.text(value);

        let link = ctx.link();
        let onpointerdown = link.callback(Msg::Down);
        let onpointermove = link.callback(Msg::Move);
        let onpointerup = link.callback(Msg::Up);
        let onpointercancel = link.callback(Msg::Up);
        let ondblclick = link.callback(|event: MouseEvent| {
            event.prevent_default();
            Msg::Reset
        });

        let onwheel = {
            let notch = Notch::new(props.step);

            link.batch_callback(move |event: WheelEvent| {
                let steps = notch.steps(&event)?;
                Some(Msg::Set(value.saturating_add(steps)))
            })
        };

        let turn = turn_of(value, props.min, props.max);
        let level = level_of(value, props.min, props.max, props.detent);

        // The one number a filling knob writes on itself; everything the dial is
        // drawn from is a share of it, so the drawing follows in one step. The
        // stylesheet's own value stands until a box has been measured.
        let size = self
            .dial
            .filter(|_| props.fill)
            .map(|dial| AttrValue::from(format!("--rotary-size:{dial:.0}px")));

        html! {
            <rotary
                ref={&self.node}
                class={classes!(
                    "rotary",
                    heat(level),
                    self.drag.is_some().then_some("turning"),
                    props.disabled.then_some("unavailable"),
                    props.fill.then_some("rotary-fill"),
                    props.class.clone(),
                )}
                style={size}
                data-test="rotary"
                data-control={props.address.map(|a| a.to_string())}
                title={self.l10n.msg(
                    "rotary-hint",
                    &args([
                        ("name", props.name.to_string()),
                        ("value", readout.clone()),
                    ]),
                )}
                {onpointerdown}
                {onpointermove}
                {onpointerup}
                {onpointercancel}
                {ondblclick}
                {onwheel}
            >
                <span
                    class="rotary-dial"
                    style={format!("--rotary-turn: {turn:.1}deg; --rotary-level: {level:.3}")}
                >
                    <span class="rotary-pointer" />
                </span>

                <span class="rotary-label">{&props.label}</span>

                // The value sits over the strip rather than in it, so reading
                // it never costs the strip a row it would have to keep forever.
                // Always rendered, and shown by CSS whenever the knob is under
                // the pointer or being turned, which covers the wheel, where
                // there is no gesture to hang it off but the pointer is on the
                // knob by definition.
                <span class="rotary-bubble">{readout}</span>
            </rotary>
        }
    }
}

impl Rotary {
    /// Take a position the pointer has landed on, clamped to the travel.
    fn set(&mut self, ctx: &Context<Self>, value: i32) -> bool {
        let props = ctx.props();
        let value = value.clamp(props.min, props.max);

        if !self.knob.set(value) {
            return false;
        }

        props.onchange.emit(value);
        true
    }
}

/// How big a dial is drawn in a box of this size.
///
/// **A square fitted to a box is `min(width, height)`**, which is the one thing
/// a stylesheet cannot work out: a percentage length resolves against one axis
/// and `aspect-ratio` carries a constraint through only while both axes are
/// automatic. So the box is measured and the dial is a share of its smaller
/// side, rounded to the step below which two dials are the same dial.
fn dial_of(width: f64, height: f64) -> f64 {
    let dial = (width.min(height) * DIAL_OF_BOX).clamp(DIAL_MIN, DIAL_MAX);
    (dial / DIAL_STEP).round() * DIAL_STEP
}

/// Where the indicator points, in degrees from straight up.
fn turn_of(value: i32, min: i32, max: i32) -> f64 {
    let span = f64::from(max - min);

    if span <= 0.0 {
        return 0.0;
    }

    let at = f64::from(value - min) / span;
    at.mul_add(SWEEP_DEG, -SWEEP_DEG / 2.0)
}

/// How far the knob is from its detent, as a fraction of the furthest it could
/// be. This is what a knob lights up by: not how much signal there is, but how
/// much of a correction is being asked for.
fn level_of(value: i32, min: i32, max: i32, detent: i32) -> f32 {
    let reach = (max - detent).abs().max((detent - min).abs());

    if reach == 0 {
        return 0.0;
    }

    ((value - detent).abs() as f32 / reach as f32).clamp(0.0, 1.0)
}

/// The colour a level is reported in: the same green, amber and red a meter
/// uses, because it is the same question: how close to the end of the range.
fn heat(level: f32) -> &'static str {
    if level >= HOT {
        "rotary-hot"
    } else if level >= WARN {
        "rotary-warn"
    } else {
        "rotary-ok"
    }
}

#[cfg(test)]
mod tests {
    use super::{Readout, heat, level_of, turn_of};
    use crate::gain;

    #[test]
    fn the_detent_points_straight_up_and_the_ends_point_at_the_ends() {
        assert_eq!(turn_of(0, -100, 100), 0.0);
        assert_eq!(turn_of(-100, -100, 100), -135.0);
        assert_eq!(turn_of(100, -100, 100), 135.0);

        // A knob whose range is a point is drawn rather than dividing by zero.
        assert_eq!(turn_of(5, 5, 5), 0.0);
    }

    #[test]
    fn a_knob_lights_by_how_far_it_is_from_its_detent_either_way() {
        assert_eq!(level_of(0, -100, 100, 0), 0.0);
        assert_eq!(level_of(-100, -100, 100, 0), 1.0);
        assert_eq!(level_of(100, -100, 100, 0), 1.0);
        assert_eq!(level_of(50, -100, 100, 0), 0.5);

        assert_eq!(heat(0.0), "rotary-ok");
        assert_eq!(heat(0.7), "rotary-warn");
        assert_eq!(heat(1.0), "rotary-hot");
    }

    #[test]
    fn a_position_reads_out_as_what_it_controls() {
        assert_eq!(Readout::Balance.text(0), "C");
        assert_eq!(Readout::Balance.text(-20), "L20");
        assert_eq!(Readout::Balance.text(gain::BALANCE_MAX), "R100");
        assert_eq!(Readout::TrimDb.text(0), "+0.0 dB");
        assert_eq!(Readout::TrimDb.text(-35), "-3.5 dB");
    }
}
