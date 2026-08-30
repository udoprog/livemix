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
//! # Why it is a strip of its own and not a mark on the widget
//!
//! Because it takes the wheel. Scrolling a fader already nudges the fader, and
//! a modifier would be a second gesture to learn and to document. A strip beside
//! the travel is its own hit target: the wheel over the strip moves the range
//! and the wheel over the fader still moves the fader, with nothing to
//! remember. Which *end* moves is which half of the strip the pointer is over,
//! which needs no modifier either.
//!
//! # It draws nothing until there is something to draw
//!
//! A control nothing is mapped to renders an empty node, so every fader and knob
//! on the desk can carry one of these for the cost of a config lookup. Which is
//! the point: the strip has to be on every mappable control or it is a feature
//! that only exists where somebody remembered to put it.

use web_sys::WheelEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{ControlAddress, ControlAddressExt, midi_mappings};
use crate::state::{Change, Listener};

/// The smallest a range is allowed to get, in the control's own steps. A range
/// collapsed to nothing is a mapping that cannot move anything, which reads as
/// a broken mapping rather than as a narrow one.
const MIN_SPAN: i32 = 1;

pub(crate) enum Msg {
    Changed,
    /// One end of one mapping's range, moved by so many steps.
    Nudge(api::MidiBindingId, End, i32),
    SetGlobal(Global),
}

/// Which end of a range the pointer is nearer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    Low,
    High,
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
}

pub(crate) struct RangeStrip {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _configs: Listener<Change<api::ConfigKey>>,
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

        Self {
            global,
            _global_handle,
            _configs,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::Nudge(id, end, steps) => {
                let span = (ctx.props().min, ctx.props().max);

                midi_mappings::edit(&self.global, id, |mapping| {
                    let mut range = mapping.range.unwrap_or(api::MidiRange::whole(span));

                    match end {
                        // Held apart by a step, not sorted: the two ends are
                        // allowed to be the other way round, which is how a
                        // mapping is inverted, and sorting them here would
                        // silently un-invert one the moment it was touched.
                        End::Low => {
                            range.low = (range.low + steps).clamp(span.0, span.1);

                            if (range.high - range.low).abs() < MIN_SPAN {
                                range.low = range.high;
                            }
                        }
                        End::High => {
                            range.high = (range.high + steps).clamp(span.0, span.1);

                            if (range.high - range.low).abs() < MIN_SPAN {
                                range.high = range.low;
                            }
                        }
                    }

                    // A range that says nothing the control does not already
                    // say is stored as nothing, so a mapping opened back up to
                    // its whole travel reads as one that was never narrowed.
                    mapping.range = (!api::MidiRange::whole(span).eq(&range)).then_some(range);
                });

                // The write is announced by the config topic, which is what
                // brings this back round; see `Global::set_config`.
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

        // The same notch the control itself takes, so dragging the range and
        // dragging the control cover the same ground per turn of the wheel.
        let notch = props.address.notch();
        let vertical = props.vertical;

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

            let style = match vertical {
                true => format!("bottom:{from:.3}%;height:{size:.3}%"),
                false => format!("left:{from:.3}%;width:{size:.3}%"),
            };

            let onwheel = ctx.link().batch_callback(move |e: WheelEvent| {
                let steps = notch.steps(&e)?;

                // The fader under this takes the wheel too, and both acting on
                // one turn would move the range and the control at once.
                e.stop_propagation();

                Some(Msg::Nudge(id, aimed(&e, vertical), steps))
            });

            html! {
                <range-strip
                    key={id.to_string()}
                    class={classes!(vertical.then_some("vertical"))}
                    data-test="range-strip"
                    data-inverted={(high < low).then(|| "true".to_string())}
                    {onwheel}
                >
                    <range-span style={style} data-test="range-span" />
                </range-strip>
            }
        });

        html! { <>{for strips}</> }
    }
}

/// **Which end of the range a turn of the wheel moves**, which is the half of
/// the strip the pointer is over.
///
/// Read off the event's own offset rather than off a measured box, so it costs
/// nothing until somebody scrolls: a strip on every fader of a mixer measuring
/// itself on every render would be a layout pass per control per frame.
fn aimed(event: &WheelEvent, vertical: bool) -> End {
    let Some(target) = event.target_dyn_into::<web_sys::Element>() else {
        return End::High;
    };

    if vertical {
        // Counted from the top by the DOM and from the bottom by the strip, so
        // the near half is the *lower* one.
        let height = f64::from(target.client_height()).max(1.0);
        return match f64::from(event.offset_y()) > height / 2.0 {
            true => End::Low,
            false => End::High,
        };
    }

    let width = f64::from(target.client_width()).max(1.0);

    match f64::from(event.offset_x()) < width / 2.0 {
        true => End::Low,
        false => End::High,
    }
}
