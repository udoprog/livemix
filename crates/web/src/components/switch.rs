use yew::prelude::*;

use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Whether the setting is on.
    pub(crate) on: bool,
    /// Fired with the state the press would put it in, never with the state it
    /// is already in.
    pub(crate) onchange: Callback<bool>,
    /// What a browser test presses it by, and what a `data-test` selector finds
    /// it as. The setting's own key on the pages that have one.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Tooltip. The row's label and its hint say what the setting is on most
    /// surfaces, so this is left unset there.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    /// Whether the setting cannot be changed from here.
    ///
    /// **Still drawn, and still saying which state it is in.** A setting the
    /// running audio backend has no answer for is one somebody stored and one
    /// that comes back the day they run on a stack that does have an answer, so
    /// the value is worth showing even where the press does nothing. Why it is
    /// disabled belongs beside it, in the words of whoever knows: see
    /// `BackendCapabilities`, which is where every use of this so far comes from.
    #[prop_or_default]
    pub(crate) disabled: bool,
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
#[function_component]
pub(crate) fn Switch(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let onclick = {
        let onchange = props.onchange.clone();
        let on = props.on;
        Callback::from(move |_: MouseEvent| onchange.emit(!on))
    };

    let on = props.on;

    html! {
        <button
            type="button"
            class={classes!("form-toggle", "form-switch", on.then_some("active"))}
            aria-pressed={on.to_string()}
            disabled={props.disabled}
            data-test={props.test.clone()}
            title={props.title.clone()}
            {onclick}
        >
            <span
                class={classes!("icon", if on { "check" } else { "x-mark" })}
                aria-hidden="true"
            />
            <span>{l10n.text(if on { "settings-on" } else { "settings-off" })}</span>
        </button>
    }
}
