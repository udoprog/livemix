use api::Insertion;
use yew::prelude::*;

use crate::class;
use crate::components::{Choice, Select, insertion_choices, point_button};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    /// The strip the signal goes to or comes from.
    pub(crate) target: T,
    /// What the strip picker reads, where the chosen option's own label is
    /// not the right one.
    #[prop_or_default]
    pub(crate) target_label: Option<AttrValue>,
    pub(crate) target_aria: AttrValue,
    pub(crate) targets: Vec<Choice<T>>,
    pub(crate) target_prompt: AttrValue,
    pub(crate) target_test: AttrValue,
    pub(crate) ontarget: Callback<T>,
    /// Where along that strip.
    pub(crate) point: Insertion,
    pub(crate) point_prompt: AttrValue,
    pub(crate) point_test: AttrValue,
    pub(crate) onpoint: Callback<Insertion>,
    /// Whether the strip has nothing along it to tap.
    #[prop_or_default]
    pub(crate) point_disabled: bool,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// **A strip and a point along it, as one control**: the strip's picker
/// joined to the insertion point's glyph. Where a lane plays back, where it
/// records from and where the player feeds in are all this one question.
#[function_component]
pub(crate) fn RoutePicker<T>(props: &Props<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
    let l10n = use_ctx::<Phrases>();

    let point = props.point.to_tap();

    let title = AttrValue::from(format!(
        "{}: {}",
        props.point_prompt,
        l10n.text(point.label())
    ));

    let button = point_button(point, title, props.point_test.clone());

    html! {
        <span class={classes!(class::JOINED, class::ROUTE_PICKER, props.class.clone())}>
            <Select<T>
                current={props.target.clone()}
                current_label={props.target_label.clone()}
                options={props.targets.clone()}
                prompt={props.target_prompt.clone()}
                test={props.target_test.clone()}
                aria_label={props.target_aria.clone()}
                class={class::ROUTE_TARGET}
                disabled={props.disabled}
                onchange={props.ontarget.clone()} />
            <Select<Insertion>
                current={point}
                disabled={props.disabled || props.point_disabled}
                {button}
                options={insertion_choices(&l10n, Insertion::ALL)}
                prompt={props.point_prompt.clone()}
                test={props.point_test.clone()}
                onchange={props.onpoint.clone()} />
        </span>
    }
}
