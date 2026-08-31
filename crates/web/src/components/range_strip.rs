//! **How much of a control's travel a MIDI mapping reaches, drawn on the
//! control.**
//!
//! A mapping sweeps the whole of what it names unless somebody narrows it, and
//! narrowing is what makes a short throw useful: a fader given the six decibels
//! either side of unity moves the mix by an amount a hand can place, where the
//! same fader over the whole travel spends most of its length in the range
//! nobody mixes in. That is worth nothing if it cannot be seen, so it is drawn
//! where the control is.
//!
//! # Editing a range is a mode, and while it is on the control does not act
//!
//! **Nothing is drawn until somebody asks**, through *Edit range* on the
//! control's own menu. Armed, the strip appears and the control underneath goes
//! inert: no turning the knob, no moving the fader. Let go -- by losing focus,
//! clicking anywhere else, tabbing away -- and the strip disappears again.
//!
//! **This is the second design, and the first is worth knowing about.** The
//! strip used to be visible on every mapped control all the time and armed only
//! for gestures, and the two gestures were kept *separable*: armed, the wheel
//! over the strip moved the range and the wheel over the fader still moved the
//! fader. That is what made a three-pixel hit target acceptable, and it is what
//! made the strip unusable on a **rotary** -- a knob's strip is drawn under it,
//! so anywhere a hand actually goes is the knob, and editing a knob's range just
//! turned the knob. Panning the range wanted the middle button for the same
//! reason, which was a second lock on a door the mode had already shut.
//!
//! An exclusive mode costs the separability and buys a hit target the size of
//! the control, which is the only way the knob case works at all. What it also
//! costs is the at-a-glance sign that a range is narrowed; that is read in the
//! mapping window now, and was given up deliberately.
//!
//! # It draws nothing until there is something to draw
//!
//! A control nothing is mapped to renders an empty node, so every fader and knob
//! on the desk can carry one of these for the cost of a config lookup. Which is
//! the point: the strip has to be on every mappable control or it is a feature
//! that only exists where somebody remembered to put it.

use wasm_bindgen::JsCast;
use web_sys::{Element, PointerEvent, WheelEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::{ControlAddress, ControlAddressExt, midi_mappings};
use crate::l10n::L10n;
use crate::state::{Change, Listener};
use crate::wheel::Notch;

/// The smallest a range is allowed to get, in the control's own steps. A range
/// collapsed to nothing is a mapping that cannot move anything, which reads as
/// a broken mapping rather than as a narrow one.
const MIN_SPAN: i32 = 1;

/// **How far one turn of the wheel moves a range's ends.**
///
/// Not the control's own notch, which is what this used. A trim's notch is ten
/// of a four-hundred-and-eighty-step travel, and both ends moving ten is about
/// eleven degrees of a knob's two-hundred-and-seventy-degree sweep -- a couple of
/// pixels of arc on a knob drawn at twenty-three, with nothing printing the ends.
/// One turn looked like nothing happening, which is a control that reads as
/// broken rather than as fine.
///
/// A share of the travel instead, so a turn is the same visible amount on any
/// control however it is counted. The control's own notch is the *floor*, since
/// a share smaller than the smallest move a position can make would be a turn
/// that genuinely does nothing; and the fine pass is that notch, which is where
/// the old behaviour lives on for somebody who wants it.
pub(crate) fn range_notch(address: ControlAddress, span: (i32, i32)) -> Notch {
    /// How many turns it takes to close a whole travel.
    const TURNS: i32 = 24;

    let own = address.notch();
    let share = span.1.saturating_sub(span.0) / TURNS;

    Notch::new(share.max(own.coarse()))
}

/// **Grow or shrink every range on one control, about its own middle.**
///
/// A free function and not a message, because the range is one of the things a
/// control *is* rather than a thing sitting on it: a knob has to be able to
/// answer for its own range without a child component racing it for the same
/// wheel. `Rotary` calls this, and so does the strip -- so which of the two the
/// browser hands the event to stops mattering.
///
/// Both ends move, by half the amount each. It used to move *one* end,
/// whichever the pointer was nearer, so the same gesture did two different
/// things depending on a pixel -- and from the whole travel two of the four
/// combinations were clamped to nothing at all.
///
/// Positive grows. Answers whether anything moved.
pub(crate) fn resize(
    global: &Global,
    address: ControlAddress,
    span: (i32, i32),
    steps: i32,
) -> bool {
    let mut moved = false;

    for (id, _) in midi_mappings::mappings_of(global, address) {
        midi_mappings::edit(global, id, |mapping| {
            let range = mapping.range.unwrap_or(api::MidiRange::whole(span));
            let next = grown(range, steps, span);

            if next == range {
                return;
            }

            // A range that says nothing the control does not already say is
            // stored as nothing, so one opened back up to its whole travel reads
            // as one that was never narrowed.
            mapping.range = (!api::MidiRange::whole(span).eq(&next)).then_some(next);
            moved = true;
        });
    }

    moved
}

/// One range, grown by `steps` about its middle and held inside the travel.
///
/// The ends are not sorted on the way out: which way round they are is how a
/// mapping says it is inverted, and sorting here would silently un-invert one
/// the moment it was touched.
fn grown(range: api::MidiRange, steps: i32, span: (i32, i32)) -> api::MidiRange {
    let inverted = range.high < range.low;
    let (low, high) = (range.low.min(range.high), range.low.max(range.high));

    // Half each way, with the odd step going to the low end so that a single
    // notch is never a no-op.
    let low = low.saturating_sub(steps - steps / 2).clamp(span.0, span.1);
    let high = high.saturating_add(steps / 2).clamp(span.0, span.1);

    // Shrunk past nothing, the two meet rather than crossing: crossing them
    // would invert a range nobody asked to invert.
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
    /// One end of one mapping's range, moved by so many steps.
    /// Grow or shrink every range on this control about its middle.
    Resize(i32),
    /// The middle button gone down on one mapping's strip, and where.
    Grab(api::MidiBindingId, PointerEvent),
    /// The pointer moved while a strip is held.
    Slide(PointerEvent),
    Release(PointerEvent),
    /// The whole range moved by a keyboard, which has no half of the strip to
    /// be over and so gets the one gesture that needs no aim.
    Shift(api::MidiBindingId, i32),
    ArmedChanged,
    Done,
    SetGlobal(Global),
    SetL10n(L10n),
}

/// A shift in progress: which mapping, where the pointer went down, how long the
/// strip is, and where the range stood when it was grabbed.
///
/// The ends are held from the moment of the grab rather than read back each
/// move, so the drag is measured against one origin: reading them back
/// accumulates the clamp at either end, and a range dragged into the bottom and
/// out again comes back narrower than it went in.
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
    /// The control's whole travel, which is what a range is a part of.
    pub(crate) min: i32,
    pub(crate) max: i32,
    /// Whether the control it sits on runs bottom to top rather than left to
    /// right. A fader is vertical; a knob's strip is drawn under it.
    #[prop_or_default]
    pub(crate) vertical: bool,
    /// **How wide an arc the control sweeps, in degrees**, for a control that
    /// is round. `None` is a straight one and draws a bar.
    ///
    /// Handed down rather than assumed, because it is the *rotary* that decides
    /// where its own indicator points: a ring drawn on its own idea of the
    /// geometry would mark a range that does not line up with the positions the
    /// knob reaches.
    #[prop_or_default]
    pub(crate) sweep: Option<f64>,
    /// **Editable without being armed**, for the one place where editing the
    /// range is the whole reason the strip is on screen: the mapping's own
    /// window. There is no fader under it there to protect from a stray scroll.
    #[prop_or_default]
    pub(crate) always: bool,
}

pub(crate) struct RangeStrip {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _configs: Listener<Change<api::ConfigKey>>,
    _armed: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Whether this strip is the one open for editing. Held rather than read at
    /// render so that arming it can also *focus* it, which is what makes losing
    /// focus the way out.
    armed: bool,
    node: NodeRef,
    drag: Option<Drag>,
}

impl Component for RangeStrip {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(Msg::SetGlobal))
            .expect("missing global");

        // A mapping is a config row, so this is the only thing that moves it.
        let _configs = global.on_config(link.callback(|_| Msg::Changed));
        let _armed = global.on_midi_range_edit(link.callback(|()| Msg::ArmedChanged));

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(Msg::SetL10n))
            .expect("missing l10n");

        let armed = ctx.props().always || armed(&global, ctx.props().address);

        Self {
            global,
            _global_handle,
            _configs,
            _armed,
            l10n,
            _l10n_handle,
            armed,
            node: NodeRef::default(),
            drag: None,
        }
    }

    /// **Focused as it is armed**, which is what makes losing focus the way out
    /// of the edit. A strip that has to be aimed at and clicked before the wheel
    /// worked would be two presses to open one that the menu already opened.
    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        if !self.armed {
            return;
        }

        let Some(element) = self.node.cast::<web_sys::HtmlElement>() else {
            return;
        };

        // Only where it is not already: focusing on every render would take the
        // caret back off whatever the page moved it to.
        if let Some(document) = web_sys::window().and_then(|w| w.document())
            && document.active_element().as_ref() != Some(element.as_ref())
        {
            let _ = element.focus();
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::ArmedChanged => {
                let armed = ctx.props().always || armed(&self.global, ctx.props().address);

                if self.armed == armed {
                    return false;
                }

                self.armed = armed;

                // A strip let go of mid-drag keeps no grip on the pointer.
                if !armed {
                    self.drag = None;
                }

                true
            }
            // Blur, or Escape. Not a second press on the strip: the press that
            // ends an edit is the press that starts whatever comes next, and it
            // has already landed somewhere else by the time this arrives.
            Msg::Done => {
                if ctx.props().always {
                    return false;
                }

                self.global.set_midi_range_edit(None);
                false
            }
            Msg::Shift(id, steps) => {
                if !self.armed {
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
            Msg::Resize(steps) => {
                if !self.armed {
                    return false;
                }

                let span = (ctx.props().min, ctx.props().max);
                resize(&self.global, ctx.props().address, span, steps);

                // The write is announced by the config topic, which is what
                // brings this back round; see `Global::set_config`.
                false
            }
            // **Only a range that is narrower than the travel can be moved.** A
            // range that is the whole travel has nowhere to go, and a drag that
            // does nothing is worse than one that is refused: it reads as a
            // control that has stopped answering.
            Msg::Grab(id, event) => {
                // **A plain drag, because being armed is already the lock.**
                // This wanted the middle button as well, which was a second
                // lock on a door the mode had shut: the strip refuses every
                // gesture unless armed, so nothing was being protected from a
                // stray press. It was also required in the mapping window,
                // where `armed` is always true and there was never anything
                // underneath to protect at all.
                if !self.armed {
                    return false;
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

                // The control underneath does not act while its range is being
                // edited, but the *browser* still would: a drag over a widget
                // selects text unless it is told not to.
                event.prevent_default();
                event.stop_propagation();

                // Held, so the drag keeps arriving after the pointer has left
                // the three pixels the strip is wide.
                let _ = target.set_pointer_capture(event.pointer_id());

                // **Measured on the strip, never on what was pressed.** A drag
                // is scaled by the travel it is moving the range along, and
                // `event.target()` is whichever element the pointer landed on --
                // which for a press on the blue indicator is the *indicator*.
                // Scaling by that measures the mapped part instead of the whole,
                // so a range narrowed to a tenth of its travel panned ten times
                // too fast: grabbing the thing you can see was the one place the
                // gesture flew away.
                //
                // The padded hit band either side is drawn by the strip's own
                // `::before`, which is not a target, so a press on the grey came
                // out right and hid this.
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
                    // Up is more, which is the way the strip is drawn and the
                    // way every control on a console goes.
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

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let span = (props.min, props.max);

        // Nothing to narrow. A switch is one step wide, and a range across it
        // would be a strip that cannot be moved and says nothing.
        if props.max.saturating_sub(props.min) <= MIN_SPAN {
            return Html::default();
        }

        let mapped = midi_mappings::mappings_of(&self.global, props.address);

        if mapped.is_empty() {
            return Html::default();
        }

        // **Drawn only while it is being edited.** It used to be on every mapped
        // control all the time, so a mixer wore a row of blue marks nobody was
        // reading -- and the one moment they say something is the moment
        // somebody is moving them. Where a range is narrowed is read in the
        // mapping window instead; that is the deliberate cost.
        //
        // `always` is the mapping window's own strip, where editing the range is
        // the whole reason the window is open.
        if !self.armed {
            return Html::default();
        }

        // **A share of the travel, not the control's own notch.** A notch is
        // tuned to moving a control, and moving a *range* by it was a couple of
        // pixels of arc; see `range_notch`.
        let notch = range_notch(props.address, span);
        let vertical = props.vertical;
        let armed = self.armed;

        let strips = mapped.into_iter().map(|(id, mapping)| {
            let range = mapping.range.unwrap_or(api::MidiRange::whole(span));
            let (low, high) = range.within(span);

            // Drawn from the lower of the two so an inverted range is the same
            // strip in the same place: which way round the ends are is what the
            // *mapping* does with them, not where the strip is.
            let (start, end) = (low.min(high), low.max(high));
            let width = f64::from(props.max - props.min).max(1.0);

            let from = f64::from(start - props.min) / width * 100.0;
            let size = f64::from(end - start) / width * 100.0;

            // **A knob's range is an arc around the knob**, not a bar beneath
            // it -- the same shape as the thing it describes, and a target the
            // size of the control rather than three pixels under it.
            //
            // The geometry comes from the *rotary*, which is what decides where
            // its own indicator points. Computed here so that one sweep answers
            // for both: a ring drawn on its own numbers would mark a range that
            // does not line up with the positions the knob actually reaches.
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

            let onblur = ctx.link().callback(|_: FocusEvent| Msg::Done);

            // **The keyboard gets the gesture that needs no aim.** Which end the
            // wheel moves is which half of the strip the pointer is over, and a
            // keyboard is over nothing -- so the arrows move the whole window,
            // which is the one whole-range act there is.
            let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
                let step = match e.key().as_str() {
                    "Escape" => return Some(Msg::Done),
                    "ArrowUp" | "ArrowRight" => notch.coarse(),
                    "ArrowDown" | "ArrowLeft" => -notch.coarse(),
                    _ => return None,
                };

                // Or the arrows scroll the panel this is on.
                e.prevent_default();
                Some(Msg::Shift(id, step))
            });

            // **The same call the control itself makes**, so whichever of the
            // two the browser hands the event to, the answer is identical and
            // the ordering stops mattering. `steps` is what calls
            // `prevent_default`, so reaching it is also what keeps the page from
            // scrolling out from under the gesture.
            let onwheel = ctx.link().batch_callback(move |e: WheelEvent| {
                let steps = notch.steps(&e)?;
                e.stop_propagation();

                Some(Msg::Resize(steps))
            });

            html! {
                <range-strip
                    ref={armed.then(|| self.node.clone()).unwrap_or_default()}
                    key={id.to_string()}
                    class={classes!(
                        vertical.then_some("vertical"),
                        props.sweep.is_some().then_some("round"),
                        armed.then_some("editing"),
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
        });

        html! { <>{for strips}</> }
    }
}

/// Whether this strip is the one open for editing.
fn armed(global: &Global, address: ControlAddress) -> bool {
    *global.midi_range_edit().borrow() == Some(address)
}

/// **The same range, `steps` further along**, held to `span` without changing
/// how wide it is.
///
/// Clamped as a window rather than end by end: clamping each end on its own
/// squeezes the range against the end of the travel, so a range dragged into the
/// bottom and back out comes back narrower than it went in. The width is what a
/// shift is *not* allowed to change, so it is the thing the clamp preserves.
fn shifted(from: (i32, i32), steps: i32, span: (i32, i32)) -> api::MidiRange {
    let (low, high) = from;
    let (bottom, top) = (low.min(high), low.max(high));

    // How far it can go each way before an end of the window leaves the travel.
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
    ///
    /// The clamp is on the window rather than on each end, because clamping the
    /// ends separately squeezes the range flat against the end of the travel and
    /// there is nothing to open it back up with -- the width having been lost on
    /// the way in.
    #[test]
    fn a_shift_into_an_end_and_back_is_where_it_started() {
        let span = (0, 1000);
        let from = (250, 750);

        let bottom = shifted(from, -5000, span);
        assert_eq!((bottom.low, bottom.high), (0, 500));

        let top = shifted(from, 5000, span);
        assert_eq!((top.low, top.high), (500, 1000));

        // And a shift of nothing is exactly what it was.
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
