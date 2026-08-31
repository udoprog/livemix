//! A knob that is turned rather than slid.

use wasm_bindgen::UnwrapThrowExt;
use web_sys::Element;
use yew::prelude::*;

use crate::Global;
use crate::components::{ControlAddress, RangeStrip};
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{L10n, args};
use crate::param;
use crate::state::Listener;
use crate::ui::SizeWatch;
use crate::wheel::Notch;

/// How far the pointer travels to sweep a knob from one end of its range to the
/// other. Roughly a strip's height, so a full sweep is one comfortable drag.
const TRAVEL_PX: f64 = 180.0;

/// How much of the box a filling knob's dial takes, and the bounds it is held
/// between.
const DIAL_OF_BOX: f64 = 0.68;
const DIAL_MIN: f64 = 16.0;
const DIAL_MAX: f64 = 220.0;

/// How finely the dial follows the box, in pixels.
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
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Readout {
    TrimDb,
    Balance,
    Gain,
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
    pointer: i32,
    origin: f64,
    from: i32,
}

pub(crate) enum Msg {
    LearnChanged,
    EditingChanged,
    SetGlobal(Global),
    Down(PointerEvent),
    Move(PointerEvent),
    Up(PointerEvent),
    Set(i32),
    /// Grow or shrink this knob's mapped range, about its middle.
    ResizeRange(ControlAddress, (i32, i32), i32),
    Reset,
    SetL10n(L10n),
    Resize(f64, f64),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: i32,
    pub(crate) min: i32,
    pub(crate) max: i32,
    #[prop_or_default]
    pub(crate) detent: i32,
    pub(crate) label: AttrValue,
    pub(crate) name: AttrValue,
    pub(crate) readout: Readout,
    #[prop_or(1)]
    pub(crate) step: i32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) fill: bool,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) onchange: Callback<i32>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

pub(crate) struct Rotary {
    /// Whether this is the control livemix is waiting to learn. Watched here
    /// rather than handed down, for the reason `Slider` gives.
    learning: bool,
    /// **Whether this knob's *range* is being edited**, in which case the knob
    /// itself does not turn: range editing is a mode and the control under it
    /// goes inert. Watched here for the same reason `learning` is -- the state
    /// is the desk's and changes without this component's props moving.
    editing: bool,
    global: Global,
    _global_handle: ContextHandle<Global>,
    _midi_learn: Listener<()>,
    _range_edit: Listener<()>,
    knob: Knob<i32>,
    drag: Option<Drag>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    node: NodeRef,
    size: SizeWatch,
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

        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(Msg::SetGlobal))
            .expect_throw("missing global");

        let _midi_learn = global.on_midi_learn(link.callback(|()| Msg::LearnChanged));
        let learning = learning(&global, ctx.props().address);

        let _range_edit = global.on_midi_range_edit(link.callback(|()| Msg::EditingChanged));
        let editing = editing(&global, ctx.props().address);

        Self {
            learning,
            editing,
            global,
            _global_handle,
            _midi_learn,
            _range_edit,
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
            Msg::SetGlobal(global) => {
                self.global = global;
                self.reread_learning(ctx)
            }
            Msg::LearnChanged => self.reread_learning(ctx),
            Msg::EditingChanged => self.reread_editing(ctx),
            // **The knob's own range, written straight to the mapping.** It
            // comes back round through the config topic, so there is nothing
            // local to keep in step; see `range_strip::resize`, which the ring
            // calls too so that either path is the same answer.
            Msg::ResizeRange(address, span, steps) => {
                crate::components::range_strip::resize(&self.global, address, span, steps);
                false
            }
            // **Inert while its own range is being edited.** Editing a range is
            // a mode, and the whole reason it can be a mode is that the control
            // stops competing for the gesture -- which is what makes the target
            // the size of the knob rather than the three pixels of a strip
            // drawn under it. See `components::range_strip`.
            Msg::Down(event) => {
                if ctx.props().disabled || self.editing {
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
            // The wheel and the double-click go the same way as the drag while
            // the range is being edited; see `Msg::Down`.
            Msg::Set(value) => {
                if ctx.props().disabled || self.editing {
                    return false;
                }

                self.set(ctx, value)
            }
            Msg::Reset => {
                if ctx.props().disabled || self.editing {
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

        // A knob handed a different address is a different control, so what it
        // says about being learned has to move with it.
        let relearned = ctx.props().address != old.address && self.reread_learning(ctx);

        moved || relearned || ctx.props().disabled != old.disabled || ctx.props().class != old.class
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
            // Two different questions, so two different notches: how far a turn
            // moves the knob, and how far it opens or closes a range. See
            // `range_strip::range_notch`.
            let notch = Notch::new(props.step);
            let range_notch = props.address.map(|address| {
                crate::components::range_strip::range_notch(address, (props.min, props.max))
            });

            // **The knob answers for its own range**, rather than going inert and
            // hoping the ring gets the event instead.
            //
            // Going inert was worse than doing nothing. `Notch::steps` is what
            // calls `prevent_default`, and returning early never reached it -- so
            // a wheel over the dial while the range was open was handed straight
            // back to the browser, the panel scrolled, and the knob went out from
            // under the pointer. What that reads as is the edit ending and some
            // other control moving, because by the second turn the pointer is
            // over one.
            //
            // The ring is a child of this element and stops what it catches, so
            // whichever of the two the browser picks now does the same thing.
            let editing = self.editing;
            let address = props.address;
            let span = (props.min, props.max);

            link.batch_callback(move |event: WheelEvent| {
                if editing {
                    let steps = range_notch?.steps(&event)?;
                    return address.map(|address| Msg::ResizeRange(address, span, steps));
                }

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
                    self.learning.then_some("learning"),
                    props.class.clone(),
                )}
                style={size}
                data-test="rotary"
                data-control={props.address.map(|a| a.to_string())}
                data-learning={self.learning.then(|| "true".to_string())}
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

                    if let Some(address) = props.address {
                        // **Inside the dial, which is the circle it rings.** The
                        // dial is square by `aspect-ratio` and the rotary around
                        // it is not -- it is a column holding the dial, the label
                        // and the bubble -- so a ring inset against the rotary
                        // took that column's shape and came out an ellipse.
                        //
                        // Told the sweep the indicator above uses, so the arc
                        // marks the positions the knob actually reaches.
                        <RangeStrip
                            {address}
                            min={props.min}
                            max={props.max}
                            sweep={SWEEP_DEG}
                        />
                    }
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
    /// Re-read whether this is the control being learned, reporting whether the
    /// answer moved.
    /// Re-read whether this knob's range is being edited, reporting whether the
    /// answer moved.
    fn reread_editing(&mut self, ctx: &Context<Self>) -> bool {
        let editing = editing(&self.global, ctx.props().address);

        if self.editing == editing {
            return false;
        }

        self.editing = editing;
        true
    }

    fn reread_learning(&mut self, ctx: &Context<Self>) -> bool {
        let learning = learning(&self.global, ctx.props().address);

        if self.learning == learning {
            return false;
        }

        self.learning = learning;
        true
    }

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

/// Whether what livemix is waiting to learn is the control this is drawn for. A
/// knob with no address is never it, there being nothing to compare.
fn learning(global: &Global, address: Option<ControlAddress>) -> bool {
    address.is_some() && *global.midi_learn().borrow() == address
}

/// Whether this control's range is the one open for editing, in which case the
/// control itself does not take a gesture; see `components::range_strip`.
fn editing(global: &Global, address: Option<ControlAddress>) -> bool {
    address.is_some() && *global.midi_range_edit().borrow() == address
}
