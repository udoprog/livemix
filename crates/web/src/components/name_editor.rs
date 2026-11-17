//! **A name edited where it is shown**: one field with accept and cancel
//! beside it, the way a file manager renames in place. Recordings, projects
//! and folders are all renamed through it, and a new folder is named in it.

use web_sys::{HtmlInputElement, KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::{homes_of, refocus_later};

#[derive(Properties, PartialEq)]
pub(crate) struct NameEditorProps {
    /// The handle on the whole editor.
    pub(crate) test: AttrValue,
    /// The handle on the field.
    pub(crate) field: AttrValue,
    /// The handle on accept.
    pub(crate) save: AttrValue,
    /// The handle on cancel.
    pub(crate) cancel: AttrValue,
    /// A glyph ahead of the field, for an editor standing on its own rather
    /// than in the place of a name.
    #[prop_or_default]
    pub(crate) icon: Option<AttrValue>,
    /// What the field holds, said to a reader and shown while it is empty.
    pub(crate) label: AttrValue,
    /// What accepting does.
    pub(crate) save_label: AttrValue,
    /// A name shown faintly while the field is empty, where an empty name
    /// means something other than nothing.
    #[prop_or_default]
    pub(crate) placeholder: Option<AttrValue>,
    pub(crate) value: AttrValue,
    pub(crate) valid: bool,
    /// Why the name was refused, in plain words, shown under the field.
    #[prop_or_default]
    pub(crate) problem: Option<AttrValue>,
    /// The field's text whenever it changes, typed or not: a field the host
    /// has not heard from is put back to the host's value on its next redraw.
    pub(crate) oninput: Callback<String>,
    pub(crate) onsubmit: Callback<()>,
    pub(crate) oncancel: Callback<()>,
}

/// **The field a name is typed in.** It takes the hand as it opens with the
/// name already chosen, so typing replaces it; Enter accepts and Escape
/// leaves without changing anything. Either way the hand goes back to what
/// the name belongs to -- the row, the folder, or the window -- so the
/// window's own keys still reach it.
#[function_component]
pub(crate) fn NameEditor(props: &NameEditorProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let input = use_node_ref();

    {
        let input = input.clone();
        use_effect_with((), move |()| {
            let homes = input
                .cast::<HtmlInputElement>()
                .and_then(|input| {
                    _ = input.focus();
                    input.select();
                    input.parent_element()
                })
                .and_then(|form| form.parent_element())
                .map(|around| homes_of(&around))
                .unwrap_or_default();

            move || refocus_later(homes)
        });
    }

    let onsubmit = {
        let onsubmit = props.onsubmit.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            onsubmit.emit(());
        })
    };

    let oninput = {
        let oninput = props.oninput.clone();
        Callback::from(move |event: InputEvent| {
            oninput.emit(event.target_unchecked_into::<HtmlInputElement>().value())
        })
    };

    let onchange = {
        let oninput = props.oninput.clone();
        Callback::from(move |event: Event| {
            oninput.emit(event.target_unchecked_into::<HtmlInputElement>().value())
        })
    };

    let onkeydown = {
        let oncancel = props.oncancel.clone();
        Callback::from(move |event: KeyboardEvent| {
            if event.key() == "Escape" {
                event.prevent_default();
                event.stop_propagation();
                oncancel.emit(());
            }
        })
    };

    let oncancel = {
        let oncancel = props.oncancel.clone();
        Callback::from(move |_: MouseEvent| oncancel.emit(()))
    };

    let stop = Callback::from(|event: MouseEvent| event.stop_propagation());
    let placeholder = props.placeholder.clone().unwrap_or(props.label.clone());

    html! {
        <form class={class::NAME_EDITOR} data-test={props.test.clone()} {onsubmit} onclick={stop.clone()} oncontextmenu={stop}>
            if let Some(icon) = &props.icon {
                <icon name={icon.clone()} aria-hidden="true" />
            }
            <input ref={input} class={class::INPUT_TEXT} type="text" data-test={props.field.clone()} aria-label={props.label.clone()} {placeholder} value={props.value.clone()} {oninput} {onchange} {onkeydown} />
            <span class={class::SEGMENTED}>
                <button type="submit" class={classes!(plinth::class::BUTTON, plinth::class::ICON, plinth::class::PRIMARY, (!props.valid).then_some(class::DISABLED))} disabled={!props.valid} data-test={props.save.clone()} aria-label={props.save_label.clone()} title={props.save_label.clone()}><icon name="check" /></button>
                <button type="button" class={classes!(plinth::class::BUTTON, plinth::class::ICON)} data-test={props.cancel.clone()} aria-label={l10n.text("cancel")} title={l10n.text("cancel")} onclick={oncancel}><icon name="x-mark" /></button>
            </span>
            if let Some(problem) = &props.problem {
                <p class={class::NAME_EDITOR_PROBLEM} role="alert" data-test={format!("{}-problem", props.test)}>{problem.clone()}</p>
            }
        </form>
    }
}
