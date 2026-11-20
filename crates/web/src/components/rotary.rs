//! A knob that is turned rather than slid.

use web_sys::{Element, HtmlElement};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{ControlAddress, RangeStrip};
use crate::ctx::link_ctx;
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{Phrases, args};
use crate::param;
use crate::state::Listener;
use crate::travel::Travel;
use crate::ui::{SizeWatch, said};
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
            Readout::Gain => format!(
                "{} dB",
                gain::to_db(gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS))
            ),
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
    ResizeRange(ControlAddress, (i32, i32), i32),
    Reset,
    SetL10n(Phrases),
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
    /// What to say instead of the reading, for a knob that is greyed and owes
    /// the pointer a reason.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) fill: bool,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) onchange: Callback<i32>,
    /// Draw at caption size, label included, where the dial stands among
    /// small text such as a menu.
    #[prop_or_default]
    pub(crate) compact: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
}

pub(crate) struct Rotary {
    learning: bool,
    editing: bool,
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _midi_learn: Listener<()>,
    _range_edit: Listener<()>,
    knob: Knob<i32>,
    drag: Option<Drag>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    node: NodeRef,
    size: SizeWatch,
    dial: Option<f64>,
}

impl Component for Rotary {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));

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
            Msg::ResizeRange(address, span, steps) => {
                if let Some(id) = crate::components::range_strip::editing_of(&self.global, address)
                {
                    crate::components::range_strip::resize(&self.global, id, span, steps);
                }

                false
            }
            Msg::Down(event) => {
                if ctx.props().disabled || self.editing {
                    return false;
                }

                if let Some(element) = event.target_dyn_into::<Element>() {
                    _ = element.set_pointer_capture(event.pointer_id());
                }

                event.prevent_default();
                focus(&self.node);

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
                if ctx.props().disabled || self.editing {
                    return false;
                }

                self.set(ctx, value)
            }
            Msg::Reset => {
                if ctx.props().disabled || self.editing {
                    return false;
                }

                self.drag = None;
                self.set(ctx, ctx.props().detent)
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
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

    /// Everything a knob is drawn from is compared, which is what a named list
    /// of the fields that matter kept failing to be: it left out the title, the
    /// detent and the readout, so a knob whose reading changed to decibels, or
    /// whose greyed-out reason arrived, went on drawing the old one.
    ///
    /// The list would be every field but `onchange` anyway, and comparing that
    /// one costs a redraw only where a call site hands over a callback it built
    /// this render. Of the four places a knob is drawn three hand it one built
    /// once and kept, and the fourth is a lane's menu, which is drawn only
    /// while it is open. That is the trade a fader and a slider already take.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let props = ctx.props();
        let moved = self.knob.offer(props.value);

        let relearned = props.address != old.address && self.reread_learning(ctx);

        moved || relearned || props != old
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
            let range_notch = props.address.map(|address| {
                crate::components::range_strip::range_notch(address, (props.min, props.max))
            });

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

        let live = !props.disabled && !self.editing;

        let onkeydown = live.then(|| {
            let notch = Notch::new(props.step);
            let (min, max, detent) = (props.min, props.max, props.detent);

            link.batch_callback(move |event: KeyboardEvent| {
                let to = key_to(event.key().as_str(), value, notch, min, max, detent)?;

                event.prevent_default();

                Some(Msg::Set(to))
            })
        });

        let travel = Travel::new(value, props.min, props.max, props.detent);
        let turn = turn_of(travel.at);
        let level = level_of(value, props.min, props.max, props.detent);

        let size = self
            .dial
            .filter(|_| props.fill)
            .map(|dial| AttrValue::from(format!("--rotary-size:{dial:.0}px")));

        html! {
            <rotary
                ref={&self.node}
                class={classes!(
                    class::ROTARY,
                    heat(level),
                    self.drag.is_some().then_some(class::TURNING),
                    props.disabled.then_some(class::UNAVAILABLE),
                    props.fill.then_some(class::ROTARY_FILL),
                    props.compact.then_some(class::ROTARY_COMPACT),
                    self.learning.then_some(class::LEARNING),
                    props.class.clone(),
                )}
                style={size}
                data-test="rotary"
                data-control={props.address.map(|a| a.to_string())}
                data-learning={self.learning.then(|| "true".to_string())}
                role="slider"
                aria-orientation="vertical"
                aria-valuemin={props.min.to_string()}
                aria-valuemax={props.max.to_string()}
                aria-valuenow={value.to_string()}
                aria-valuetext={readout.clone()}
                aria-disabled={props.disabled.then(|| said(true))}
                tabindex={(!props.disabled).then_some("0")}
                title={match props.title.clone() {
                    Some(title) => title,
                    None => AttrValue::from(self.l10n.msg(
                        "rotary-hint",
                        &args([
                            ("name", props.name.to_string()),
                            ("value", readout.clone()),
                        ]),
                    )),
                }}
                {onpointerdown}
                {onpointermove}
                {onpointerup}
                {onpointercancel}
                {ondblclick}
                {onwheel}
                {onkeydown}
            >
                <span
                    class={classes!(class::ROTARY_DIAL, self.editing.then_some(class::EDITING))}
                    style={format!(
                        "--rotary-turn: {turn:.1}deg; \
                         --rotary-from: {:.1}deg; --rotary-to: {:.1}deg",
                        stop_of(travel.from),
                        stop_of(travel.to),
                    )}
                >
                    <span class={class::ROTARY_POINTER} />

                    if let Some(address) = props.address {
                        <RangeStrip
                            {address}
                            min={props.min}
                            max={props.max}
                            sweep={SWEEP_DEG}
                        />
                    }
                </span>

                <span class={class::ROTARY_LABEL}>{&props.label}</span>

                <span class={class::ROTARY_BUBBLE}>{readout}</span>

            </rotary>
        }
    }
}

impl Rotary {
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

    /// Re-read whether this is the control being learned, reporting whether the
    /// answer moved.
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

/// Take the focus a press would otherwise have handed over. The pointer down
/// calls `prevent_default` so a drag off the knob does not select the page
/// around it, and that is the same default action that moves the focus, so a
/// knob pressed by the hand would otherwise be a knob the keys cannot reach.
fn focus(node: &NodeRef) {
    let Some(element) = node.cast::<HtmlElement>() else {
        return;
    };

    _ = element.focus();
}

/// Where a key press takes a knob, or `None` for a key the knob does not
/// answer and leaves to whatever is around it. The arrows move a single step,
/// the page keys a whole notch of the wheel's, and Home and End go to the ends:
/// the vocabulary the fader and the slider already answer to, so a knob is not
/// a third control to learn.
///
/// Delete and Backspace go back to the detent, which a double-click was the
/// only way to reach: a knob a hand never touched could not be put back at all.
/// They mean *take this away* everywhere else on the desk -- a note, a band --
/// and what they take away here is the correction that was dialled in.
fn key_to(key: &str, value: i32, notch: Notch, min: i32, max: i32, detent: i32) -> Option<i32> {
    let step = match key {
        "ArrowUp" | "ArrowRight" => 1,
        "ArrowDown" | "ArrowLeft" => -1,
        "PageUp" => notch.coarse(),
        "PageDown" => -notch.coarse(),
        "Home" => return Some(min),
        "End" => return Some(max),
        "Delete" | "Backspace" => return Some(detent.clamp(min, max)),
        _ => return None,
    };

    Some(value.saturating_add(step).clamp(min, max))
}

/// How big a dial is drawn in a box of this size.
fn dial_of(width: f64, height: f64) -> f64 {
    let dial = (width.min(height) * DIAL_OF_BOX).clamp(DIAL_MIN, DIAL_MAX);
    (dial / DIAL_STEP).round() * DIAL_STEP
}

/// Where the indicator points, in degrees from straight up.
fn turn_of(at: f64) -> f64 {
    at.mul_add(SWEEP_DEG, -SWEEP_DEG / 2.0)
}

/// Where a share of the travel sits on the ring, in the conic gradient's own
/// degrees. The gradient starts at the bottom, which is where the gap that
/// makes the ends of the sweep legible as ends is.
fn stop_of(at: f64) -> f64 {
    at.mul_add(SWEEP_DEG, (360.0 - SWEEP_DEG) / 2.0)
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
        class::HOT
    } else if level >= WARN {
        class::WARN
    } else {
        "ok"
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
    address.is_some_and(|address| {
        crate::components::range_strip::editing_of(global, address).is_some()
    })
}

#[cfg(test)]
mod tests {
    use yew::{AttrValue, Callback, Classes};

    use super::{Props, Readout, heat, key_to, level_of, stop_of, turn_of};
    use crate::class;
    use crate::components::ControlAddress;
    use crate::gain;
    use crate::travel::Travel;
    use crate::wheel::Notch;

    /// A knob to move one field of at a time.
    fn props() -> Props {
        Props {
            value: 0,
            min: -100,
            max: 100,
            detent: 0,
            label: AttrValue::from("Trim"),
            name: AttrValue::from("trim"),
            readout: Readout::TrimDb,
            step: 1,
            disabled: false,
            title: None,
            fill: false,
            address: None,
            onchange: Callback::noop(),
            compact: false,
            class: Classes::new(),
        }
    }

    /// Where a value on this range points and sweeps to, the way the view
    /// reads it.
    fn at(value: i32, min: i32, max: i32) -> f64 {
        Travel::new(value, min, max, 0).at
    }

    #[test]
    fn the_detent_points_straight_up_and_the_ends_point_at_the_ends() {
        assert_eq!(turn_of(at(0, -100, 100)), 0.0);
        assert_eq!(turn_of(at(-100, -100, 100)), -135.0);
        assert_eq!(turn_of(at(100, -100, 100)), 135.0);

        assert_eq!(turn_of(at(5, 5, 5)), 0.0);
    }

    #[test]
    fn the_ring_sweeps_from_the_detent_and_not_from_the_end() {
        let ends = Travel::new(0, -100, 100, 0);
        assert_eq!(stop_of(ends.from), stop_of(ends.to));
        assert_eq!(stop_of(ends.from), 180.0);

        let below = Travel::new(-100, -100, 100, 0);
        assert_eq!((stop_of(below.from), stop_of(below.to)), (45.0, 180.0));

        let above = Travel::new(100, -100, 100, 0);
        assert_eq!((stop_of(above.from), stop_of(above.to)), (180.0, 315.0));

        let gain = Travel::new(100, 0, 100, 0);
        assert_eq!((stop_of(gain.from), stop_of(gain.to)), (45.0, 315.0));
    }

    #[test]
    fn a_knob_lights_by_how_far_it_is_from_its_detent_either_way() {
        assert_eq!(level_of(0, -100, 100, 0), 0.0);
        assert_eq!(level_of(-100, -100, 100, 0), 1.0);
        assert_eq!(level_of(100, -100, 100, 0), 1.0);
        assert_eq!(level_of(50, -100, 100, 0), 0.5);

        assert_eq!(heat(0.0), "ok");
        assert_eq!(heat(0.7), class::WARN);
        assert_eq!(heat(1.0), class::HOT);
    }

    /// **A knob answers the keys a fader answers.** The arrows are a step, the
    /// page keys a notch of the wheel's, and the ends are the ends -- reached
    /// as themselves rather than by adding until the clamp catches, so a knob
    /// with a thousand steps of travel is one press from either end.
    #[test]
    fn a_knob_takes_the_same_keys_a_fader_does() {
        let notch = Notch::new(10);

        for key in ["ArrowUp", "ArrowRight"] {
            assert_eq!(key_to(key, 0, notch, -100, 100, 0), Some(1), "{key}");
        }

        for key in ["ArrowDown", "ArrowLeft"] {
            assert_eq!(key_to(key, 0, notch, -100, 100, 0), Some(-1), "{key}");
        }

        assert_eq!(key_to("PageUp", 0, notch, -100, 100, 0), Some(10));
        assert_eq!(key_to("PageDown", 0, notch, -100, 100, 0), Some(-10));
        assert_eq!(key_to("Home", 0, notch, -100, 100, 0), Some(-100));
        assert_eq!(key_to("End", 0, notch, -100, 100, 0), Some(100));
    }

    /// **A knob has a key back to its detent.** A double-click was the only way
    /// back, so a knob reached by the keyboard could not be put back at all;
    /// Delete and Backspace both do it, which is what they do to everything
    /// else on the desk that was added to it.
    ///
    /// The detent is answered as itself and taken from the props rather than
    /// worked out, so a gain knob whose rest is unity goes to unity and not to
    /// silence.
    #[test]
    fn a_knob_has_a_key_back_to_its_detent() {
        let notch = Notch::new(10);

        for key in ["Delete", "Backspace"] {
            assert_eq!(key_to(key, 55, notch, -100, 100, 0), Some(0), "{key}");
            assert_eq!(key_to(key, 0, notch, 0, 100, 70), Some(70), "{key}");
        }
    }

    /// **A detent outside the travel is still inside it**, a knob being handed
    /// its range and its rest separately and nothing promising the second is
    /// within the first.
    #[test]
    fn a_key_back_to_the_detent_stays_on_the_travel() {
        let notch = Notch::new(10);

        assert_eq!(key_to("Delete", 0, notch, -100, 100, 500), Some(100));
        assert_eq!(key_to("Delete", 0, notch, -100, 100, -500), Some(-100));
    }

    /// **A key the knob does not answer is left alone**, which is what lets a
    /// knob standing in a menu be tabbed past and the menu still be dismissed
    /// from on top of it.
    #[test]
    fn a_key_a_knob_does_not_turn_on_is_left_where_it_was() {
        let notch = Notch::new(10);

        for key in ["Enter", " ", "Escape", "Tab", "a"] {
            assert_eq!(key_to(key, 0, notch, -100, 100, 0), None, "{key}");
        }
    }

    /// **A key press never leaves the travel**, at either end, and does not
    /// wrap around the far side of an integer getting there.
    #[test]
    fn a_key_press_stops_at_the_ends_of_the_travel() {
        let notch = Notch::new(10);

        assert_eq!(key_to("ArrowUp", 100, notch, -100, 100, 0), Some(100));
        assert_eq!(key_to("ArrowDown", -100, notch, -100, 100, 0), Some(-100));
        assert_eq!(key_to("PageUp", 95, notch, -100, 100, 0), Some(100));
        assert_eq!(key_to("PageDown", -95, notch, -100, 100, 0), Some(-100));

        let wide = Notch::new(i32::MAX);
        assert_eq!(
            key_to("PageUp", i32::MAX, wide, 0, i32::MAX, 0),
            Some(i32::MAX)
        );
        assert_eq!(
            key_to("PageDown", i32::MIN, wide, i32::MIN, 0, 0),
            Some(i32::MIN)
        );
    }

    /// **Every field a knob is drawn from tells two knobs apart.** What
    /// `changed` asks is whether the props moved, so what it is worth rests on
    /// this: a field the comparison cannot see is a field the knob goes stale
    /// on, which is what a named list of three of them had already done to the
    /// title, the detent and the readout.
    #[test]
    fn every_field_a_knob_is_drawn_from_tells_two_apart() {
        type Move = (&'static str, fn(&mut Props));
        let moves: [Move; 13] = [
            ("value", |p| p.value = 1),
            ("min", |p| p.min = -50),
            ("max", |p| p.max = 50),
            ("detent", |p| p.detent = 10),
            ("label", |p| p.label = AttrValue::from("Balance")),
            ("name", |p| p.name = AttrValue::from("balance")),
            ("readout", |p| p.readout = Readout::Balance),
            ("step", |p| p.step = 10),
            ("disabled", |p| p.disabled = true),
            ("title", |p| {
                p.title = Some(AttrValue::from("nothing reaches"))
            }),
            ("fill", |p| p.fill = true),
            ("class", |p| p.class = Classes::from("wide")),
            ("address", |p| {
                p.address = Some(ControlAddress::Global {
                    control: api::GlobalControl::Play,
                });
            }),
        ];

        for (field, moved) in moves {
            let mut props = props();
            moved(&mut props);

            assert!(props != self::props(), "a knob ignores its {field}");
        }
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
