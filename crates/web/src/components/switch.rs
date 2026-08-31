use yew::prelude::*;

use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) on: bool,
    pub(crate) onchange: Callback<bool>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) check: bool,
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
}

/// A setting that is on or off, as the one button it is.
///
/// **A run of two toggles is how one of several is picked, and a thing against
/// its own absence is not several.** The pair could only ever disagree, so it
/// was one switch drawn twice — and, being a run, it grew to hold whichever of
/// its two labels was the longer sentence. That is how half the settings pages
/// came to be read as prose: *A muted strip* answered by *Is still heard*
/// against *Stays silent*, one sentence split across a label and two buttons,
/// where the label had to be read to know what either button meant.
///
/// So the control says only which of the two states it is in, and what those
/// states *mean* is left to whatever names the setting — a form row's label and
/// the hint behind it. **What tells this apart from a genuine choice between two
/// named things is whether one of the options is the absence of the other**: a
/// muted strip is either still heard or not, where a zoom follows either the
/// playhead or the pointer and neither is the lack of the other.
///
/// A named choice is [`crate::components::Select`], whether there are two of
/// them or five: a row answers with the answer, and a run of buttons of which
/// all but one are always wrong takes the width of the longest name to say so.
///
/// It is a component rather than a helper on the one page that first needed it,
/// so that the next surface with something to switch wears this and not a
/// button of its own that has come to look almost like it.
///
/// # Two forms of the one control
///
/// **Stated** is the default: a glyph and the word *On* or *Off*, for a form row
/// whose label has already named the setting. **Checked** ([`Props::check`]) is
/// a box that is ticked or empty, carrying the setting's own name, for a run of
/// settings inside a row that has no label column to name them from. Both are
/// the same component because they are the same question, and a second one
/// would be a second answer to what a boolean looks like — which is exactly
/// what this file's own existence is an argument against.
#[function_component]
pub(crate) fn Switch(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let onclick = {
        let onchange = props.onchange.clone();
        let on = props.on;
        Callback::from(move |_: MouseEvent| onchange.emit(!on))
    };

    let on = props.on;

    // **A box that is empty when it is off, rather than a box holding a cross.**
    // The tick says yes and its absence says no, which is what makes a run of
    // them scannable — a column of ticks and crosses is two symbols to tell
    // apart at every row, where a column of ticks is one to count.
    //
    // The box is drawn by the stylesheet rather than by a glyph of its own:
    // there is no empty-box icon in the set, and a box that is a border is one
    // that takes the control's own colour when it is active without a second
    // rule saying so.
    let body = match &props.label {
        Some(label) if props.check => html! {
            <>
                <span class="switch-box" aria-hidden="true">
                    if on {
                        <span class="icon check" />
                    }
                </span>
                <span>{label.clone()}</span>
            </>
        },
        // Unnamed, which is a row that has already named it: a plugin's
        // parameter row, where the name is the row's own first column.
        None if props.check => html! {
            <span class="switch-box" aria-hidden="true">
                if on {
                    <span class="icon check" />
                }
            </span>
        },
        // The stated form: a glyph and the word for the state it is in.
        _ => html! {
            <>
                <span
                    class={classes!("icon", if on { "check" } else { "x-mark" })}
                    aria-hidden="true"
                />
                <span>{l10n.text(if on { "settings-on" } else { "settings-off" })}</span>
            </>
        },
    };

    html! {
        <button
            type="button"
            class={classes!(
                "form-toggle",
                "form-switch",
                props.check.then_some("form-switch-check"),
                // **Nothing in it but the box**, so it wears no button. See
                // `.form-switch-bare`: the ground the checked form keeps is
                // there to sit behind a *name*, and there is no name here.
                (props.check && props.label.is_none()).then_some("form-switch-bare"),
                on.then_some("active"),
            )}
            aria-pressed={on.to_string()}
            disabled={props.disabled}
            data-test={props.test.clone()}
            title={props.title.clone()}
            {onclick}
        >
            {body}
        </button>
    }
}
