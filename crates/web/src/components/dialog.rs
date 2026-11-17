use sockel::{ButtonSize, Dismiss, Gap, stack};
use yew::prelude::*;

use crate::class;
use crate::ui::later;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The panel's test id, and with `-close` after it the close press's.
    pub(crate) test: AttrValue,
    pub(crate) icon: AttrValue,
    pub(crate) title: AttrValue,
    /// The panel's own class, which sizes it.
    #[prop_or_default]
    pub(crate) class: Classes,
    /// What the dialog holds, for a host that looks inside it.
    #[prop_or_default]
    pub(crate) panel: NodeRef,
    /// Keys pressed in what the dialog holds. A host that has its own use for
    /// Escape there stops it and closes itself.
    #[prop_or_default]
    pub(crate) onkeydown: Option<Callback<KeyboardEvent>>,
    /// Presses standing in the header before the close press.
    #[prop_or_default]
    pub(crate) actions: Html,
    pub(crate) on_close: Callback<()>,
    pub(crate) children: Children,
}

/// **A dialog over a dimmed desk**: sockel's dialog with the glyph and
/// presses of the desk's header, what it holds taking the keyboard as it
/// opens.
#[function_component]
pub(crate) fn Dialog(props: &Props) -> Html {
    // A host that takes the keys decides what Escape in its own content means,
    // so sockel's own close on that press is left out.
    let host_escape = use_mut_ref(|| false);

    let onkeydown = props.onkeydown.clone().map(|host| {
        let host_escape = host_escape.clone();

        Callback::from(move |event: KeyboardEvent| {
            if event.key() == "Escape" {
                *host_escape.borrow_mut() = true;
                let host_escape = host_escape.clone();
                later(
                    0,
                    Callback::from(move |()| *host_escape.borrow_mut() = false),
                );
            }

            host.emit(event);
        })
    });

    let on_dismiss = {
        let on_close = props.on_close.clone();

        Callback::from(move |why: Dismiss| {
            if !(why == Dismiss::Escape && host_escape.replace(false)) {
                on_close.emit(());
            }
        })
    };

    html! {
        <sockel::Dialog
            open=true
            {on_dismiss}
            title={props.title.clone()}
            icon={html! { <icon name={props.icon.clone()} class={class::DIALOG_GLYPH} aria-hidden="true" /> }}
            class={classes!(class::DESK_DIALOG, props.class.clone())}
            testid={props.test.clone()}
            close_testid={AttrValue::from(format!("{}-close", props.test))}
            head_actions={props.actions.clone()}
            flush=true
            sheet=false
            close_size={ButtonSize::Regular}
        >
            <div ref={props.panel.clone()} class={classes!(stack(Gap::None), sockel::class::GROW, class::DIALOG_CONTENT)} tabindex="-1" data-autofocus="" {onkeydown}>
                {props.children.clone()}
            </div>
        </sockel::Dialog>
    }
}
