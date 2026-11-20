//! The language picker in the toolbar: a flag button that opens a
//! [`ContextMenu`] listing every shipped [`Locale`] by its own name. The labels
//! are endonyms ("English"), so they read the same whatever language the rest of
//! the UI is in and are deliberately not localized.

use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::{Locale, Phrases};
use crate::ui::ContextMenu;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) current: Locale,
    pub(crate) onselect: Callback<Locale>,
}

#[function_component]
pub(crate) fn LanguageSelector(props: &Props) -> Html {
    let _l10n = use_ctx::<Phrases>();
    let open = use_state(|| false);
    let anchor = use_node_ref();

    let on_toggle = {
        let open = open.clone();
        use_callback(*open, move |_: MouseEvent, now| open.set(!*now))
    };

    let on_close = {
        let open = open.clone();
        use_callback((), move |(), ()| open.set(false))
    };

    let current = props.current;

    html! {
        <>
            <button
                ref={anchor.clone()}
                class={class::LANG_SELECT}
                title={current.label()}
                onclick={on_toggle}
            >
                <flag code={current.flag()} />
            </button>

            if *open {
                <ContextMenu anchor={anchor.clone()} {on_close}>
                    { for Locale::ALL.iter().copied().map(|lang| {
                        let onselect = props.onselect.clone();
                        let open = open.clone();

                        let on_click = Callback::from(move |_| {
                            open.set(false);
                            onselect.emit(lang);
                        });

                        let active = lang == current;

                        html! {
                            <sockel::MenuItem
                                class={classes!(active.then_some(class::ACTIVE))}
                                onclick={on_click}
                            >
                                <span class={class::MENU_LINE}>
                                    <flag code={lang.flag()} class={class::MENU_GLYPH} />
                                    <span>{lang.label()}</span>
                                </span>
                            </sockel::MenuItem>
                        }
                    }) }
                </ContextMenu>
            }
        </>
    }
}
