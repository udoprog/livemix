//! Every analyzer setting there is, as ordinary settings rows.
//!
//! **Drawn in two places and written once.** The settings window has an
//! Analyzer page, and the analyzer itself has a section behind an
//! [`Expander`](crate::components::Expander) — because the one thing a settings
//! page cannot show you is the effect of the setting, and every answer here is a
//! decision about a *picture*. Choosing how far down a plot reads from a page
//! that is not showing the plot is choosing by memory.
//!
//! Two surfaces drawing the same settings is how they come to disagree about
//! what a setting is called or looks like, so this is a component and the rows
//! it draws are `form::chooser` — the same rows every other setting in the
//! application is drawn as.
//!
//! # What is a setting, and what is a view
//!
//! Not everything on an analyzer is here. The range, the colours and the two
//! ballistics say how a plot is *read*, and are settings. Which readings are on
//! screen ([`RtaView`](crate::components::RtaView)), where the seam between them
//! stands, and which sources this panel is drawing are what one panel is
//! *showing* — the same kind of answer the routing matrix's own filters are, and
//! they stay on the panel with the plot they are about.

use yew::prelude::*;

use crate::components::{
    AnalyzerConfig, AnalyzerRange, AnalyzerScheme, Attack, Choice, MAX_RANGE, MIN_RANGE,
    NumberField, RANGE_CHOICES, Release, form, include_current, range_label,
};
use crate::l10n::L10n;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The range and the colours, as stored. Global, so that one plot can be
    /// read against another; see [`AnalyzerConfig`].
    pub(crate) analyzer: AnalyzerConfig,
    pub(crate) onrange: Callback<AnalyzerRange>,
    pub(crate) onscheme: Callback<AnalyzerScheme>,
    /// How the bars rise and fall. The window's own rather than the surface's,
    /// which is why they arrive as values instead of being read out of
    /// `analyzer` above — an embedded analyzer keeps its own.
    pub(crate) attack: Attack,
    pub(crate) release: Release,
    pub(crate) onattack: Callback<Attack>,
    pub(crate) onrelease: Callback<Release>,
}

#[function_component]
pub(crate) fn AnalyzerSettings(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let fresh = AnalyzerConfig::default();

    // The five offered depths, plus whatever is set when that is none of them —
    // or a typed range leaves the button naming nothing, which reads as the
    // setting having been lost.
    let mut ranges = RANGE_CHOICES
        .into_iter()
        .map(|value| Choice::new(value, range_label(value)).key(value.to_string()))
        .collect::<Vec<_>>();

    include_current(
        &mut ranges,
        props.analyzer.range,
        range_label(props.analyzer.range),
        props.analyzer.range.to_string(),
    );

    // **A nearly closed set, so its menu carries a field.** A range is a number
    // with nothing to choose between, so the one time none of the offered five
    // is right the answer is typed; the same shape the buffer size and the
    // sample rate take.
    let range_field = {
        let onrange = props.onrange.clone();
        let current = props.analyzer.range;

        Callback::from(move |close: Callback<()>| {
            let onrange = onrange.clone();

            let on_commit = Callback::from(move |range: AnalyzerRange| {
                close.emit(());
                onrange.emit(range);
            });

            html! {
                <NumberField<AnalyzerRange>
                    value={Some(current)}
                    min={MIN_RANGE}
                    max={MAX_RANGE}
                    {on_commit}
                    title={AttrValue::from("dB")}
                    test="analyzer-range-custom"
                />
            }
        })
    };

    let schemes = AnalyzerScheme::ALL
        .into_iter()
        .map(|value| Choice::new(value, l10n.text(value.label())).key(value.test_name()))
        .collect();

    let attacks = Attack::ALL
        .into_iter()
        .map(|value| Choice::new(value, l10n.text(value.label())).key(value.test_name()))
        .collect();

    let releases = Release::ALL
        .into_iter()
        .map(|value| Choice::new(value, l10n.text(value.label())).key(value.test_name()))
        .collect();

    html! {
        <>
            {form::chooser_with(
                &l10n,
                "analyzer-range",
                "analyzer-range-hint",
                ranges,
                props.analyzer.range,
                props.onrange.clone(),
                props.onrange.reform(move |()| fresh.range),
                Some(range_field),
            )}

            {form::chooser(
                &l10n,
                "analyzer-scheme",
                "analyzer-scheme-hint",
                schemes,
                props.analyzer.scheme,
                props.onscheme.clone(),
                props.onscheme.reform(move |()| fresh.scheme),
            )}

            {form::chooser(
                &l10n,
                "analyzer-attack",
                "analyzer-attack-hint",
                attacks,
                props.attack,
                props.onattack.clone(),
                props.onattack.reform(|()| Attack::default()),
            )}

            {form::chooser(
                &l10n,
                "analyzer-release",
                "analyzer-release-hint",
                releases,
                props.release,
                props.onrelease.clone(),
                props.onrelease.reform(|()| Release::default()),
            )}
        </>
    }
}
