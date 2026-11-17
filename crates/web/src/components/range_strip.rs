//! **How much of a control's travel a MIDI mapping reaches, drawn on the
//! control.**

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, PointerEvent, WheelEvent};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{ControlAddress, ControlAddressExt, midi_mappings};
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::state::{Change, Listener};
use crate::wheel::Notch;

/// The smallest a range is allowed to get, in the control's own steps. A range
/// collapsed to nothing is a mapping that cannot move anything, which reads as
/// a broken mapping rather than as a narrow one.
const MIN_SPAN: i32 = 1;

/// **How far one turn of the wheel moves a range's ends.**
pub(crate) fn range_notch(address: ControlAddress, span: (i32, i32)) -> Notch {
    /// How many turns it takes to close a whole travel.
    const TURNS: i32 = 24;

    let own = address.notch();
    let share = span.1.saturating_sub(span.0) / TURNS;

    Notch::new(share.max(own.coarse()))
}

/// The mapping on this control whose range is open for editing, if any.
pub(crate) fn editing_of(global: &Global, address: ControlAddress) -> Option<api::MidiBindingId> {
    let id = (*global.midi_range_edit().borrow())?;

    midi_mappings::mappings_of(global, address)
        .into_iter()
        .any(|(held, _)| held == id)
        .then_some(id)
}

/// Grow or shrink one mapping's range, about its own middle.
pub(crate) fn resize(
    global: &Global,
    id: api::MidiBindingId,
    span: (i32, i32),
    steps: i32,
) -> bool {
    let mut moved = false;

    midi_mappings::edit(global, id, |mapping| {
        let range = mapping.range.unwrap_or(api::MidiRange::whole(span));
        let next = grown(range, steps, span);

        if next == range {
            return;
        }

        mapping.range = (!api::MidiRange::whole(span).eq(&next)).then_some(next);
        moved = true;
    });

    moved
}

/// One range, grown by `steps` about its middle and held inside the travel.
fn grown(range: api::MidiRange, steps: i32, span: (i32, i32)) -> api::MidiRange {
    let inverted = range.high < range.low;
    let (low, high) = (range.low.min(range.high), range.low.max(range.high));

    let low = low.saturating_sub(steps - steps / 2).clamp(span.0, span.1);
    let high = high.saturating_add(steps / 2).clamp(span.0, span.1);

    let (low, high) = match high - low < MIN_SPAN {
        true => {
            let middle = (low + high) / 2;
            (middle, middle)
        }
        false => (low, high),
    };

    match inverted {
        true => api::MidiRange {
            low: high,
            high: low,
        },
        false => api::MidiRange { low, high },
    }
}

pub(crate) enum Msg {
    Changed,
    Resize(api::MidiBindingId, i32),
    Grab(api::MidiBindingId, PointerEvent),
    Slide(PointerEvent),
    Release(PointerEvent),
    Shift(api::MidiBindingId, i32),
    ArmedChanged,
    Done,
    SetGlobal(Global),
    SetL10n(Phrases),
}

/// A shift in progress: which mapping, where the pointer went down, how long the
/// strip is, and where the range stood when it was grabbed.
#[derive(Clone, Copy)]
struct Drag {
    id: api::MidiBindingId,
    pointer: i32,
    origin: f64,
    length: f64,
    from: (i32, i32),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) address: ControlAddress,
    pub(crate) min: i32,
    pub(crate) max: i32,
    #[prop_or_default]
    pub(crate) vertical: bool,
    #[prop_or_default]
    pub(crate) sweep: Option<f64>,
    #[prop_or_default]
    pub(crate) binding: Option<api::MidiBindingId>,
}

pub(crate) struct RangeStrip {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _configs: Listener<Change<api::ConfigKey>>,
    _armed: Listener<()>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    editing: Option<api::MidiBindingId>,
    node: NodeRef,
    drag: Option<Drag>,
    outside: Option<Closure<dyn FnMut(PointerEvent)>>,
}

impl Component for RangeStrip {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));

        let _configs = global.on_config(link.callback(|_| Msg::Changed));
        let _armed = global.on_midi_range_edit(link.callback(|()| Msg::ArmedChanged));

        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));

        let editing = editing_of(&global, ctx.props().address);

        Self {
            global,
            _global_handle,
            _configs,
            _armed,
            l10n,
            _l10n_handle,
            editing,
            node: NodeRef::default(),
            drag: None,
            outside: None,
        }
    }

    /// **Focused as it is armed**, which is what makes losing focus the way out
    /// of the edit. A strip that has to be aimed at and clicked before the wheel
    /// worked would be two presses to open one that the menu already opened.
    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.watch_outside(ctx);

        if !self.armed() {
            return;
        }

        let Some(element) = self.node.cast::<web_sys::HtmlElement>() else {
            return;
        };

        if let Some(document) = web_sys::window().and_then(|w| w.document())
            && document.active_element().as_ref() != Some(element.as_ref())
        {
            let _ = element.focus();
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.unwatch();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::ArmedChanged => {
                let editing = editing_of(&self.global, ctx.props().address);

                if self.editing == editing {
                    return false;
                }

                self.editing = editing;

                if editing.is_none() {
                    self.drag = None;
                }

                true
            }
            Msg::Done => {
                self.global.set_midi_range_edit(None);
                false
            }
            Msg::Shift(id, steps) => {
                if !self.armed() {
                    return false;
                }

                let span = (ctx.props().min, ctx.props().max);

                midi_mappings::edit(&self.global, id, |mapping| {
                    let Some(range) = mapping.range else {
                        return;
                    };

                    mapping.range = Some(shifted((range.low, range.high), steps, span));
                });

                false
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Resize(id, steps) => {
                if !self.armed() {
                    return false;
                }

                let span = (ctx.props().min, ctx.props().max);
                resize(&self.global, id, span, steps);

                false
            }
            Msg::Grab(id, event) => {
                if !self.armed() {
                    return false;
                }

                if event.button() != 0 {
                    return false;
                }

                event.prevent_default();
                event.stop_propagation();

                if let Some(element) = self.node.cast::<web_sys::HtmlElement>() {
                    let _ = element.focus();
                }

                let span = (ctx.props().min, ctx.props().max);

                let Some(mapping) = midi_mappings::mappings(&self.global)
                    .into_iter()
                    .find(|&(held, _)| held == id)
                    .map(|(_, mapping)| mapping)
                else {
                    return false;
                };

                let Some(range) = mapping.range.filter(|range| range.narrows(span)) else {
                    return false;
                };

                let Some(target) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                    return false;
                };

                let _ = target.set_pointer_capture(event.pointer_id());

                let measured = self
                    .node
                    .cast::<Element>()
                    .unwrap_or_else(|| target.clone());

                let (origin, length) = match ctx.props().vertical {
                    true => (
                        f64::from(event.client_y()),
                        f64::from(measured.client_height()),
                    ),
                    false => (
                        f64::from(event.client_x()),
                        f64::from(measured.client_width()),
                    ),
                };

                self.drag = Some(Drag {
                    id,
                    pointer: event.pointer_id(),
                    origin,
                    length: length.max(1.0),
                    from: (range.low, range.high),
                });

                false
            }
            Msg::Slide(event) => {
                let Some(drag) = self.drag.filter(|d| d.pointer == event.pointer_id()) else {
                    return false;
                };

                let span = (ctx.props().min, ctx.props().max);

                let moved = match ctx.props().vertical {
                    true => drag.origin - f64::from(event.client_y()),
                    false => f64::from(event.client_x()) - drag.origin,
                };

                let steps = (moved / drag.length * f64::from(span.1 - span.0)).round() as i32;

                midi_mappings::edit(&self.global, drag.id, |mapping| {
                    mapping.range = Some(shifted(drag.from, steps, span));
                });

                false
            }
            Msg::Release(event) => {
                if self.drag.is_some_and(|d| d.pointer == event.pointer_id()) {
                    self.drag = None;
                }

                false
            }
        }
    }

    /// While editing, the strip takes the whole control: a press has to land
    /// on it, and the control is inert then anyway. A round strip keeps its own
    /// inset against the dial, the only square box there, or the ring drawn
    /// around it would be an ellipse rather than a circle.
    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let span = (props.min, props.max);

        if props.max.saturating_sub(props.min) <= MIN_SPAN {
            return Html::default();
        }

        let Some(only) = props.binding.or(self.editing) else {
            return Html::default();
        };

        let Some((id, mapping)) = midi_mappings::mappings_of(&self.global, props.address)
            .into_iter()
            .find(|&(held, _)| held == only)
        else {
            return Html::default();
        };

        let notch = range_notch(props.address, span);
        let vertical = props.vertical;
        let armed = self.armed();

        let strip = {
            let range = mapping.range.unwrap_or(api::MidiRange::whole(span));
            let (low, high) = range.within(span);

            let (start, end) = (low.min(high), low.max(high));
            let width = f64::from(props.max - props.min).max(1.0);

            let from = f64::from(start - props.min) / width * 100.0;
            let size = f64::from(end - start) / width * 100.0;

            let style = match (props.sweep, vertical) {
                (Some(sweep), _) => {
                    let turn = sweep / 360.0;

                    format!(
                        "--range-origin:{origin:.3}deg;\
                         --range-from:{ring_from:.3}%;\
                         --range-to:{ring_to:.3}%",
                        origin = -sweep / 2.0,
                        ring_from = from * turn,
                        ring_to = (from + size) * turn,
                    )
                }
                (None, true) => format!("bottom:{from:.3}%;height:{size:.3}%"),
                (None, false) => format!("left:{from:.3}%;width:{size:.3}%"),
            };

            let onpointerdown = ctx.link().callback(move |e: PointerEvent| Msg::Grab(id, e));
            let onpointermove = ctx.link().callback(Msg::Slide);
            let onpointerup = ctx.link().callback(Msg::Release);

            let onblur = ctx.link().batch_callback(|e: FocusEvent| {
                let Some(next) = e
                    .related_target()
                    .and_then(|t| t.dyn_into::<Element>().ok())
                else {
                    return Some(Msg::Done);
                };

                let within = next.closest("range-strip").ok().flatten().is_some()
                    || next.query_selector("range-strip").ok().flatten().is_some();

                (!within).then_some(Msg::Done)
            });

            let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
                let step = match e.key().as_str() {
                    "Escape" => return Some(Msg::Done),
                    "ArrowUp" | "ArrowRight" => notch.coarse(),
                    "ArrowDown" | "ArrowLeft" => -notch.coarse(),
                    _ => return None,
                };

                e.prevent_default();
                Some(Msg::Shift(id, step))
            });

            let onwheel = ctx.link().batch_callback(move |e: WheelEvent| {
                let steps = notch.steps(&e)?;
                e.stop_propagation();

                Some(Msg::Resize(id, steps))
            });

            html! {
                <range-strip
                    ref={armed.then(|| self.node.clone()).unwrap_or_default()}
                    key={id.to_string()}
                    class={classes!(
                        vertical.then_some(class::VERTICAL),
                        props.sweep.is_some().then_some(class::ROUND),
                        armed.then_some(class::EDITING),
                    )}
                    data-test="range-strip"
                    data-editing={armed.then(|| "true".to_string())}
                    data-inverted={(high < low).then(|| "true".to_string())}
                    data-movable={(armed && range.narrows(span)).then(|| "true".to_string())}
                    tabindex={armed.then_some("0")}
                    title={self.l10n.text(match armed {
                        true => "midi-range-editing-hint",
                        false => "midi-range-hint",
                    })}
                    {onwheel}
                    {onpointerdown}
                    {onpointermove}
                    {onpointerup}
                    {onblur}
                    {onkeydown}
                >
                    <range-span style={style} data-test="range-span" />
                </range-strip>
            }
        };

        strip
    }
}

impl RangeStrip {
    /// **A press outside ends the edit too.** Losing focus is the ordinary way
    /// out, but a press on something that cannot take focus moves no focus and
    /// fires no blur, which left the strip armed until a press happened to land
    /// on something focusable.
    fn watch_outside(&mut self, ctx: &Context<Self>) {
        if self.editing.is_none() {
            self.unwatch();
            return;
        }

        if self.outside.is_some() {
            return;
        }

        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };

        let link = ctx.link().clone();
        let node = self.node.clone();

        let closure = Closure::<dyn FnMut(PointerEvent)>::new(move |event: PointerEvent| {
            let target = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Node>().ok());

            if node
                .get()
                .is_some_and(|root| root.contains(target.as_ref()))
            {
                return;
            }

            link.send_message(Msg::Done);
        });

        let _ = document
            .add_event_listener_with_callback("pointerdown", closure.as_ref().unchecked_ref());

        self.outside = Some(closure);
    }

    /// Give the listener up, which is held only while an edit is open.
    fn unwatch(&mut self) {
        let Some(closure) = self.outside.take() else {
            return;
        };

        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };

        let _ = document
            .remove_event_listener_with_callback("pointerdown", closure.as_ref().unchecked_ref());
    }

    /// Whether this strip answers gestures. **Only an edit somebody opened
    /// arms one**: the class it wears while armed is an editing affordance, and
    /// a strip armed for as long as it is drawn wears it permanently.
    fn armed(&self) -> bool {
        self.editing.is_some()
    }
}

/// **The same range, `steps` further along**, held to `span` without changing
/// how wide it is.
fn shifted(from: (i32, i32), steps: i32, span: (i32, i32)) -> api::MidiRange {
    let (low, high) = from;
    let (bottom, top) = (low.min(high), low.max(high));

    let room = (span.0 - bottom, span.1 - top);
    let steps = steps.clamp(room.0, room.1);

    api::MidiRange {
        low: low + steps,
        high: high + steps,
    }
}

#[cfg(test)]
mod tests {
    use super::shifted;

    /// **A shift moves the window and does not resize it**, which is the whole
    /// of what makes it a different gesture from moving one end.
    #[test]
    fn a_shift_keeps_the_range_as_wide_as_it_was() {
        let width = |r: api::MidiRange| r.high - r.low;

        let from = (250, 750);
        assert_eq!(width(shifted(from, 100, (0, 1000))), 500);
        assert_eq!(width(shifted(from, -100, (0, 1000))), 500);

        let moved = shifted(from, 100, (0, 1000));
        assert_eq!((moved.low, moved.high), (350, 850));
    }

    /// **Driven into an end and back out, it is the range it started as.**
    #[test]
    fn a_shift_into_an_end_and_back_is_where_it_started() {
        let span = (0, 1000);
        let from = (250, 750);

        let bottom = shifted(from, -5000, span);
        assert_eq!((bottom.low, bottom.high), (0, 500));

        let top = shifted(from, 5000, span);
        assert_eq!((top.low, top.high), (500, 1000));

        let still = shifted(from, 0, span);
        assert_eq!((still.low, still.high), from);
    }

    /// **An inverted range shifts as the window it is**, rather than being
    /// quietly sorted on the way through: which way round the ends are is what
    /// the mapping does with them, and a shift is not the gesture that decides
    /// it.
    #[test]
    fn an_inverted_range_stays_inverted() {
        let moved = shifted((750, 250), 100, (0, 1000));
        assert_eq!((moved.low, moved.high), (850, 350));

        let clamped = shifted((750, 250), 5000, (0, 1000));
        assert_eq!((clamped.low, clamped.high), (1000, 500));
    }
}
