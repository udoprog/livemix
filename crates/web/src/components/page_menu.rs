//! A window's own list of pages.

use yew::prelude::*;

use crate::class;
use crate::components::{Choice, Face, Select, choices};

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    pub(crate) current: T,
    pub(crate) options: Vec<Choice<T>>,
    pub(crate) prompt: AttrValue,
    /// Whether the window has room to stand the list open beside what it picks.
    /// False folds it back into the one button every other [`Select`] is.
    pub(crate) standing: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) button: Option<Callback<Face, Html>>,
    pub(crate) onchange: Callback<T>,
}

/// **The same list, folded or standing**: one button with the pages behind it
/// where the window is too narrow to spare the room, and a `<menu>` standing
/// open down the side where it is not.
///
/// The rows are the same rows either way - `Select`'s own, built by
/// [`choices`] - so what a reader presses, what it is called and what a test
/// reads it by do not change with the width. `test` names the button when it is
/// folded and the menu itself when it is standing, and either carries the key of
/// the page it is at: one selector says "the picker is there, at this page"
/// against both.
#[function_component]
pub(crate) fn PageMenu<T>(props: &Props<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
    if !props.standing {
        return html! {
            <Select<T>
                soft=false
                current={props.current.clone()}
                options={props.options.clone()}
                prompt={props.prompt.clone()}
                test={props.test.clone()}
                button={props.button.clone()}
                onchange={props.onchange.clone()}
            />
        };
    }

    let at = props
        .options
        .iter()
        .find(|choice| choice.value == props.current)
        .and_then(|choice| choice.key.clone());

    html! {
        <menu
            class={classes!(class::PAGE_MENU, props.class.clone())}
            data-test={props.test.clone()}
            data-choice={at}
            aria-label={props.prompt.clone()}
        >
            {choices(&props.current, &props.options, props.onchange.clone(), true)}
        </menu>
    }
}
