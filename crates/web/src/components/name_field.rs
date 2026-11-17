//! A name typed over what is already there.

use crate::class;
use web_sys::HtmlInputElement;
use yew::prelude::*;

pub(crate) enum Msg {
    Typed(String),
    Commit,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The committed name, read only while nothing is being typed.
    pub(crate) name: AttrValue,
    #[prop_or_default]
    pub(crate) placeholder: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// What a finished edit means: left with Enter, or by looking away.
    pub(crate) oncommit: Callback<String>,
}

/// **What is typed is held here**, for the same reason [`NumberField`] and
/// [`ValueField`] hold theirs: the panel this field stands in repaints on
/// every clock tick and every other strip's own change, and `name` reads
/// straight off the committed value on each of those. A field that read
/// `name` back into itself on every repaint would retype over a hand mid-word
/// the moment one of those repaints landed between a clear and the first
/// keystroke -- which is exactly the shape a rename losing its old name was
/// seen to fail in. `changed` is what stops it: it answers `false` unless the
/// committed name itself moved, so a repaint that has nothing to do with this
/// field never reaches its value.
///
/// [`NumberField`]: crate::components::NumberField
/// [`ValueField`]: crate::components::ValueField
pub(crate) struct NameField {
    typed: Option<AttrValue>,
}

impl Component for NameField {
    type Message = Msg;
    type Properties = Props;

    fn create(_: &Context<Self>) -> Self {
        Self { typed: None }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Props) -> bool {
        let props = ctx.props();
        let moved = props.name != old.name;

        if moved {
            self.typed = None;
        }

        moved || props.placeholder != old.placeholder
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Typed(value) => {
                self.typed = Some(AttrValue::from(value));
                false
            }
            Msg::Commit => {
                let Some(typed) = self.typed.take() else {
                    return false;
                };

                ctx.props().oncommit.emit(typed.to_string());
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let value = self.typed.clone().unwrap_or_else(|| props.name.clone());

        let oninput = ctx.link().callback(|e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::Typed(input.value())
        });

        let onblur = ctx.link().callback(|_: FocusEvent| Msg::Commit);

        let onkeydown = ctx.link().batch_callback(|e: KeyboardEvent| {
            e.key().eq_ignore_ascii_case("enter").then_some(Msg::Commit)
        });

        html! {
            <input
                class={class::INPUT_TEXT}
                data-test={props.test.clone()}
                type="text"
                {value}
                placeholder={props.placeholder.clone()}
                {oninput}
                {onblur}
                {onkeydown} />
        }
    }
}
