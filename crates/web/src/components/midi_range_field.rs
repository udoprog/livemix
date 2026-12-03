//! **How much of a control's travel a mapping reaches, said in a form.**
//!
//! The same question [`RangeStrip`](crate::components::RangeStrip) answers on
//! the control itself, asked where there is no control: the mapping's settings
//! window has nothing under it to lie over, so this is drawn in the flow of the
//! form like every other row rather than as an overlay parked on top of one.
//!
//! **The band and the two numbers are one control.** The numbers say where the
//! ends are and the band says what that leaves; inverting swaps which end is
//! which without moving the band, and the whole-travel press is the way back to
//! a mapping nobody has narrowed.

use sockel::{Align, ClusterProps, Gap, Justify, stack};
use yew::prelude::*;

use crate::class;
use crate::components::{Number, NumberField, form};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

/// Where a range's band starts and how much of the travel it covers, both as
/// percentages of the whole. Which end is low is not a question the band
/// answers - an inverted range covers the same stretch as its upright twin, and
/// says which way round it runs by how it is filled.
fn band(range: api::MidiRange, span: (i32, i32)) -> (f64, f64) {
    let (low, high) = range.within(span);
    let (start, end) = (low.min(high), low.max(high));

    let travel = f64::from(span.1.saturating_sub(span.0)).max(1.0);

    let from = f64::from(start.saturating_sub(span.0)) / travel * 100.0;
    let size = f64::from(end.saturating_sub(start)) / travel * 100.0;

    (from.clamp(0.0, 100.0), size.clamp(0.0, 100.0 - from))
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) min: i32,
    pub(crate) max: i32,
    pub(crate) range: Option<api::MidiRange>,
    pub(crate) onchange: Callback<Option<api::MidiRange>>,
}

/// The whole of what a mapping's reach is set by: a band over the travel, the
/// two ends as numbers, and the two presses that turn it round or give it all
/// back.
#[function_component]
pub(crate) fn MidiRangeField(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let span = (props.min, props.max);
    let range = props.range.unwrap_or(api::MidiRange::whole(span));
    let (low, high) = range.within(span);
    let narrowed = props.range.is_some();
    let inverted = high < low;

    let (from, size) = band(range, span);
    let style = format!("left:{from:.3}%;width:{size:.3}%");

    let on_low = {
        let onchange = props.onchange.clone();
        Callback::from(move |low| onchange.emit(Some(api::MidiRange { low, high })))
    };

    let on_high = {
        let onchange = props.onchange.clone();
        Callback::from(move |high| onchange.emit(Some(api::MidiRange { low, high })))
    };

    let on_invert = {
        let onchange = props.onchange.clone();

        Callback::from(move |_| {
            onchange.emit(Some(api::MidiRange {
                low: high,
                high: low,
            }))
        })
    };

    let on_whole = {
        let onchange = props.onchange.clone();
        Callback::from(move |_: MouseEvent| onchange.emit(None))
    };

    html! {
        <>
        {form::heading(&l10n, "midi-config-range", None)}

        <div
            class={classes!(stack(Gap::Snug), class::FORM_WIDE)}
            data-test="midi-range-field"
            data-inverted={inverted.to_string()}
        >
            <div class={class::RANGE_FIELD_TRACK}>
                <div class={classes!(class::RANGE_FIELD_BAND, inverted.then_some(class::INVERTED))} style={style} data-test="midi-range-band" />
            </div>

            <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::RANGE_FIELD_ENDS)}>
                <span class={class::RANGE_FIELD_END}>{span.0}</span>
                <span class={class::RANGE_FIELD_END}>{span.1}</span>
            </div>
        </div>

        {form::unmarked(
            &l10n,
            "midi-config-range-low",
            html! {
                <NumberField<i32>
                    number={
                        Number::new(Some(low), span.0, span.1)
                            .title(l10n.text("midi-config-range-low-hint"))
                            .test("midi-range-low")
                    }
                    on_commit={on_low} />
            },
        )}

        {form::unmarked(
            &l10n,
            "midi-config-range-high",
            html! {
                <NumberField<i32>
                    number={
                        Number::new(Some(high), span.0, span.1)
                            .title(l10n.text("midi-config-range-high-hint"))
                            .test("midi-range-high")
                    }
                    on_commit={on_high} />
            },
        )}

        {form::switched_with_mark(
            &l10n,
            "midi-config-invert",
            None,
            html! {
                <sockel::Switch
                    on={inverted}
                    testid="midi-range-invert"
                    label={l10n.text("midi-config-invert-hint")}
                    on_change={on_invert} />
            },
            None,
        )}

        if narrowed {
            <sockel::Button
                class={class::FORM_WIDE}
                testid="midi-range-whole"
                onclick={on_whole}
            >
                {l10n.text("midi-config-range-whole")}
            </sockel::Button>
        }
        </>
    }
}

#[cfg(test)]
mod tests {
    use super::band;

    /// **The band is the share of the travel the range reaches**, measured from
    /// the bottom of the travel rather than from zero: a control whose span
    /// does not start at zero would otherwise draw every range too far along.
    #[test]
    fn the_band_covers_the_share_of_the_travel_the_range_reaches() {
        let span = (0, 1000);

        assert_eq!(band(api::MidiRange::whole(span), span), (0.0, 100.0));
        assert_eq!(
            band(
                api::MidiRange {
                    low: 250,
                    high: 750
                },
                span
            ),
            (25.0, 50.0)
        );

        let offset = (-600, 600);
        assert_eq!(band(api::MidiRange::whole(offset), offset), (0.0, 100.0));
        assert_eq!(
            band(api::MidiRange { low: 0, high: 600 }, offset),
            (50.0, 50.0)
        );
    }

    /// **An inverted range draws the same band as its upright twin.** Which end
    /// is low says which way the control runs, not where the band sits, and a
    /// band that jumped to the other end of the travel on an invert would be
    /// saying the reach had changed when only its direction had.
    #[test]
    fn an_inverted_range_draws_where_its_upright_twin_does() {
        let span = (0, 1000);

        let upright = band(
            api::MidiRange {
                low: 250,
                high: 750,
            },
            span,
        );
        let inverted = band(
            api::MidiRange {
                low: 750,
                high: 250,
            },
            span,
        );

        assert_eq!(upright, inverted);
    }

    /// **An end left over from a wider control is clamped, not drawn outside.**
    /// A range is stored in the control's own positions and outlives a span
    /// that changes under it.
    #[test]
    fn a_range_wider_than_the_travel_is_held_inside_it() {
        let span = (0, 100);

        let (from, size) = band(
            api::MidiRange {
                low: -500,
                high: 900,
            },
            span,
        );

        assert_eq!((from, size), (0.0, 100.0));
    }
}
