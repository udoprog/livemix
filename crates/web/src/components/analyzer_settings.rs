//! Every analyzer setting there is, as ordinary settings rows.

use yew::prelude::*;

use crate::components::{
    AnalyzerConfig, AnalyzerRange, AnalyzerScheme, Attack, Choice, MAX_RANGE, MIN_RANGE,
    NumberField, RANGE_CHOICES, Release, form, include_current, range_label,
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

    let range_field = use_callback(
        (props.onrange.clone(), props.analyzer.range),
        move |close: Callback<()>, (onrange, current)| {
            let onrange = onrange.clone();
            let current = *current;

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
        },
    );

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
