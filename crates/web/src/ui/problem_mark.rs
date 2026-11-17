//! **The mark a recording wears once one of its controls fails** -- a
//! rebuild, a check, a repair. One component so every place that can start
//! one of those shows the same thing: the reason, on hover, and a way to see
//! the log entry it came from, on a click.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::{OpenWindows, WindowKind};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Why the last try failed, read on hover.
    pub(crate) message: AttrValue,
    pub(crate) test: AttrValue,
    #[prop_or_default]
    pub(crate) onactivate: Option<Callback<()>>,
    #[prop_or_default]
    pub(crate) history: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(ProblemMark)]
pub(crate) fn problem_mark(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();
    let open_windows = use_ctx::<OpenWindows>();

    let onactivate = props.onactivate.clone();
    let onclick = Callback::from(move |_: MouseEvent| {
        if let Some(callback) = &onactivate {
            callback.emit(());
        } else {
            open_windows.show(WindowKind::Logs);
        }
    });

    html! {
        <button
            type="button"
            class={classes!(plinth::class::BUTTON, plinth::class::ICON, plinth::class::DANGER, props.class.clone())}
            data-test={props.test.clone()}
            title={props.message.clone()}
            aria-label={l10n.text(if props.history { "problem-mark-view-history" } else { "problem-mark-view-log" })}
            {onclick}
        >
            <icon name="exclamation-triangle" />
        </button>
    }
}
