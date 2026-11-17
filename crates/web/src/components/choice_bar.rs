//! Every answer standing on the row, the one in force lit.

use yew::prelude::*;

use crate::class;
use crate::components::Choice;
use crate::ui::{press, said};

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    pub(crate) current: T,
    pub(crate) options: Vec<Choice<T>>,
    /// What the run of answers is called, for a reader who cannot see that the
    /// blocks belong together.
    pub(crate) prompt: AttrValue,
    /// Whether each answer says its name beside its picture. False where the
    /// row is tight and the pictures carry it, the titles saying the rest.
    #[prop_or(true)]
    pub(crate) named: bool,
    /// Whether the row grows with its parent instead of keeping its own size.
    #[prop_or_default]
    pub(crate) stretch: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    pub(crate) onchange: Callback<T>,
}

/// **A [`Select`](crate::components::Select) with nothing behind it**: the same
/// [`Choice`] list, but every answer standing on the row where the hand already
/// is, instead of one button that has to be opened first.
///
/// For a short, settled run of answers that is switched between rather than set
/// once - a mode, a tool, a view. Anything long enough to need scrolling, or
/// answered rarely enough that the row would be spent saying so, is a `Select`.
/// Each answer is still a `select-option` carrying its `Choice::key`, so a test
/// presses a tool here exactly as it presses a page of the settings.
#[function_component]
pub(crate) fn ChoiceBar<T>(props: &Props<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
    let answer = |choice: &Choice<T>| {
        let active = choice.value == props.current;
        let value = choice.value.clone();
        let onchange = props.onchange.clone();

        let onclick = Callback::from(move |_: MouseEvent| onchange.emit(value.clone()));

        html! {
            <block
                class={classes!(class::CHOICE, active.then_some(class::ACTIVE))}
                data-test="select-option"
                data-choice={choice.key.clone()}
                title={choice.hint.clone().unwrap_or_else(|| choice.label.clone())}
                aria-label={(!props.named).then(|| choice.label.clone())}
                role="button"
                tabindex="0"
                aria-pressed={said(active)}
                {onclick}
                onkeydown={press()}
            >
                {choice.glyph.clone()}
                if props.named {
                    <span>{choice.label.clone()}</span>
                }
            </block>
        }
    };

    html! {
        <block-row
            class={classes!(class::SEGMENTED, (!props.stretch).then_some(class::FIXED), props.class.clone())}
            role="group"
            aria-label={props.prompt.clone()}
            data-test={props.test.clone()}
        >
            {for props.options.iter().map(answer)}
        </block-row>
    }
}
