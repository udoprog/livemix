use plinth::{Align, Gap, Justify, cluster, stack};
use web_sys::HtmlElement;
use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::PortalHost;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Names the scrim, and with `-close` after it the close press.
    pub(crate) test: AttrValue,
    pub(crate) icon: AttrValue,
    pub(crate) title: AttrValue,
    /// The panel's own class, which sizes it.
    #[prop_or_default]
    pub(crate) class: Classes,
    /// The panel, for a host that looks inside it.
    #[prop_or_default]
    pub(crate) panel: NodeRef,
    /// Keys pressed in the panel. Without one, Escape closes the dialog; a
    /// host that has its own use for Escape takes the keys and closes itself.
    #[prop_or_default]
    pub(crate) onkeydown: Option<Callback<KeyboardEvent>>,
    /// Presses standing in the header before the close press.
    #[prop_or_default]
    pub(crate) actions: Html,
    pub(crate) on_close: Callback<()>,
    pub(crate) children: Children,
}

/// **A dialog over a dimmed desk**: a header naming it with its glyph, its
/// own presses and a close press, and the body under it. A press on the dim
/// around it closes it, and the panel takes the keyboard as it opens.
#[function_component]
pub(crate) fn Dialog(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();
    let portal = use_ctx::<PortalHost>();
    let overlay = use_node_ref();

    {
        let panel = props.panel.clone();
        use_effect_with((), move |()| {
            if let Some(panel) = panel.cast::<HtmlElement>() {
                let _ = panel.focus();
            }
        });
    }

    let onscrim = {
        let overlay = overlay.clone();
        let on_close = props.on_close.clone();

        Callback::from(move |event: MouseEvent| {
            let scrim = overlay
                .get()
                .zip(event.target())
                .is_some_and(|(overlay, target)| {
                    let overlay: &wasm_bindgen::JsValue = overlay.as_ref();
                    let target: &wasm_bindgen::JsValue = target.as_ref();
                    overlay == target
                });

            if scrim {
                on_close.emit(());
            }
        })
    };

    let onkeydown = props.onkeydown.clone().unwrap_or_else(|| {
        let on_close = props.on_close.clone();

        Callback::from(move |event: KeyboardEvent| {
            if event.key() == "Escape" {
                event.prevent_default();
                event.stop_propagation();
                on_close.emit(());
            }
        })
    });

    let onclose = {
        let on_close = props.on_close.clone();
        Callback::from(move |_: MouseEvent| on_close.emit(()))
    };

    portal.draw(html! {
        <dialog-overlay ref={overlay} data-test={props.test.clone()} onclick={onscrim}>
            <div ref={props.panel.clone()} class={classes!(stack(Gap::Tight), "dialog-panel", props.class.clone())} role="dialog" aria-modal="true" aria-label={props.title.clone()} tabindex="-1" {onkeydown}>
                <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), "dialog-head")}>
                    <icon name={props.icon.clone()} class="dialog-glyph" aria-hidden="true" />
                    <h2 class="fill dialog-title">{props.title.clone()}</h2>
                    {props.actions.clone()}
                    <button type="button" class={classes!(plinth::class::BUTTON, plinth::class::ICON)} data-test={format!("{}-close", props.test)} title={l10n.text("dismiss")} aria-label={l10n.text("dismiss")} onclick={onclose}>
                        <icon name="x-mark" />
                    </button>
                </div>
                {props.children.clone()}
            </div>
        </dialog-overlay>
    })
}
