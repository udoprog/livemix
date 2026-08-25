//! A section that says what it holds while it is shut, and holds it when it is
//! opened.
//!
//! **A diagnostic is read by narrowing, not by scrolling.** A panel that lists
//! every counter it has is one where the reading somebody came for is the
//! fourteenth line of forty, all but one of them zero; a panel that lists none of
//! them is one where the reading is not there at all. So each group says its own
//! headline — the one figure that decides whether the rest is worth opening —
//! and opens to the rest on a press.
//!
//! The press is an **ellipsis**, and the way back is an **x-mark**. Not a
//! chevron: a chevron is a direction, and what these do is *show more of the
//! same subject* rather than move down into a tree. The two glyphs also read as
//! a pair (there is more / put it away) where one rotating triangle only ever
//! reads as itself.
//!
//! A component rather than a shape the DSP window draws for itself, for the
//! reason every other widget here is one: the next panel with something to fold
//! away would otherwise arrive at something that almost looks like this.

use yew::prelude::*;

use crate::l10n::L10n;
use crate::ui::Help;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// What the section is called, whether or not it is open.
    pub(crate) title: AttrValue,
    /// The sentence behind the mark beside that name, for a group whose subject
    /// takes explaining. Absent draws no mark.
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    /// **What it says while it is shut**, which is the whole reason this exists.
    /// A section with nothing to say closed is one that should not have been
    /// closed.
    #[prop_or_default]
    pub(crate) summary: Html,
    /// Whatever else belongs on the head, drawn before the button: a device's
    /// way through to the page that configures it. Here rather than in the body
    /// because it is about the *subject* and stays reachable while the detail is
    /// put away.
    #[prop_or_default]
    pub(crate) actions: Html,
    pub(crate) open: bool,
    pub(crate) ontoggle: Callback<bool>,
    /// What a browser test finds it by. The head answers to this name and the
    /// button to the same name with `-toggle` on the end, so a test naming the
    /// section names the press that opens it without saying the word twice.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component]
pub(crate) fn Expander(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let onclick = {
        let ontoggle = props.ontoggle.clone();
        let open = props.open;
        Callback::from(move |_: MouseEvent| ontoggle.emit(!open))
    };

    let toggle_test = props
        .test
        .as_ref()
        .map(|test| AttrValue::from(format!("{test}-toggle")));

    let help = props.help.clone().map(|text| html! { <Help {text} /> });

    // Only while it is shut. Open, the headline is restated by the detail under
    // it, and the same figure twice on two lines reads as two figures.
    let summary = (!props.open).then(|| {
        html! { <span class="expander-summary">{props.summary.clone()}</span> }
    });

    html! {
        <div class={classes!("expander", props.open.then_some("open"))}>
            <div class="expander-head" data-test={props.test.clone()}>
                <span class="expander-title">
                    {props.title.clone()}
                    {help}
                </span>

                {summary}
                {props.actions.clone()}

                <button
                    type="button"
                    class="btn expander-toggle"
                    aria-expanded={props.open.to_string()}
                    data-test={toggle_test}
                    title={l10n.text(if props.open {
                        "expander-close"
                    } else {
                        "expander-open"
                    })}
                    {onclick}
                >
                    <span class={classes!(
                        "icon",
                        if props.open { "x-mark" } else { "ellipsis-horizontal" },
                    )} />
                </button>
            </div>

            if props.open {
                <div class="expander-body">{props.children.clone()}</div>
            }
        </div>
    }
}
