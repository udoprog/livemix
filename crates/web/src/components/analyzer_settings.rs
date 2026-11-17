//! Every analyzer setting there is, as ordinary settings rows or as rows of a
//! menu.

use yew::prelude::*;

use crate::class;
use crate::components::{
    AnalyzerConfig, AnalyzerRange, AnalyzerScheme, Attack, Choice, MAX_RANGE, MIN_RANGE, Number,
    RANGE_CHOICES, Release, Select, form, include_current, range_label,
};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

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

/// What the four settings are answered from: the values on offer, and under the
/// ranges the field taking any depth none of them is.
struct Choices {
    ranges: Vec<Choice<AnalyzerRange>>,
    range_field: Number<AnalyzerRange>,
    schemes: Vec<Choice<AnalyzerScheme>>,
    attacks: Vec<Choice<Attack>>,
    releases: Vec<Choice<Release>>,
}

/// The answers on offer, which are the same set whichever shape they are drawn
/// in. A depth the analyzer is already read at stands among the ranges even
/// when it was typed rather than picked, so the button says what is in force.
fn choices(props: &Props, l10n: &Phrases) -> Choices {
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

    Choices {
        ranges,
        range_field,
        schemes: AnalyzerScheme::ALL
            .into_iter()
            .map(|value| Choice::new(value, l10n.text(value.label())).key(value.test_name()))
            .collect(),
        attacks: Attack::ALL
            .into_iter()
            .map(|value| Choice::new(value, l10n.text(value.label())).key(value.test_name()))
            .collect(),
        releases: Release::ALL
            .into_iter()
            .map(|value| Choice::new(value, l10n.text(value.label())).key(value.test_name()))
            .collect(),
    }
}

#[function_component]
pub(crate) fn AnalyzerSettings(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let fresh = AnalyzerConfig::default();

    let Choices {
        ranges,
        range_field,
        schemes,
        attacks,
        releases,
    } = choices(props, &l10n);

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

/// **The same four settings as rows of a menu.** The analyzer's own window
/// stands them behind the View button on its toolbar rather than in a panel
/// under the plot, where they took height the plot is read in.
///
/// Each is a heading and the button answering it, since the button says the
/// value in force and not what it is for. There is no reset beside them the
/// way a settings row has one: a menu row is the answer alone, and the
/// analyzer's page still holds the rows that offer to put a setting back.
#[function_component]
pub(crate) fn AnalyzerMenu(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let Choices {
        ranges,
        range_field,
        schemes,
        attacks,
        releases,
    } = choices(props, &l10n);

    html! {
        <>
            <menu-label>{l10n.text("analyzer-range")}</menu-label>
            <menu-item class={class::MENU_FORM}>
                <Select<AnalyzerRange>
                    soft=false
                    current={props.analyzer.range}
                    options={ranges}
                    prompt={l10n.text("analyzer-range")}
                    help={l10n.text("analyzer-range-hint")}
                    onchange={props.onrange.clone()}
                    custom={Some(range_field)}
                    test="analyzer-range"
                />
            </menu-item>

            <menu-label>{l10n.text("analyzer-scheme")}</menu-label>
            <menu-item class={class::MENU_FORM}>
                <Select<AnalyzerScheme>
                    soft=false
                    current={props.analyzer.scheme}
                    options={schemes}
                    prompt={l10n.text("analyzer-scheme")}
                    help={l10n.text("analyzer-scheme-hint")}
                    onchange={props.onscheme.clone()}
                    test="analyzer-scheme"
                />
            </menu-item>

            <menu-label>{l10n.text("analyzer-attack")}</menu-label>
            <menu-item class={class::MENU_FORM}>
                <Select<Attack>
                    soft=false
                    current={props.attack}
                    options={attacks}
                    prompt={l10n.text("analyzer-attack")}
                    help={l10n.text("analyzer-attack-hint")}
                    onchange={props.onattack.clone()}
                    test="analyzer-attack"
                />
            </menu-item>

            <menu-label>{l10n.text("analyzer-release")}</menu-label>
            <menu-item class={class::MENU_FORM}>
                <Select<Release>
                    soft=false
                    current={props.release}
                    options={releases}
                    prompt={l10n.text("analyzer-release")}
                    help={l10n.text("analyzer-release-hint")}
                    onchange={props.onrelease.clone()}
                    test="analyzer-release"
                />
            </menu-item>
        </>
    }
}
