//! Every analyzer setting there is, as ordinary settings rows.

use yew::prelude::*;

use crate::components::{
    AnalyzerConfig, AnalyzerRange, AnalyzerScheme, Attack, Choice, MAX_RANGE, MIN_RANGE, Number,
    RANGE_CHOICES, Release, form, include_current, range_label,
};
use crate::ctx::use_ctx;
use crate::l10n::L10n;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) analyzer: AnalyzerConfig,
    pub(crate) onrange: Callback<AnalyzerRange>,
    pub(crate) onscheme: Callback<AnalyzerScheme>,
    pub(crate) attack: Attack,
    pub(crate) release: Release,
    pub(crate) onattack: Callback<Attack>,
    pub(crate) onrelease: Callback<Release>,
}

#[function_component]
pub(crate) fn AnalyzerSettings(props: &Props) -> Html {
    let l10n = use_ctx::<L10n>();

    let fresh = AnalyzerConfig::default();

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

    let range_field = Number::new(Some(props.analyzer.range), MIN_RANGE, MAX_RANGE)
        .title(l10n.text("number-custom"))
        .unit(l10n.text("unit-db"));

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
