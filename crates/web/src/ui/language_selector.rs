//! The language picker in the toolbar: a flag button that opens a
//! [`ContextMenu`] listing every shipped [`Locale`] by its own name. The labels
//! are endonyms ("English"), so they read the same whatever language the rest of
//! the UI is in and are deliberately not localized.

use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::{L10n, Locale};
use crate::ui::{ContextMenu, MenuItem};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) current: Locale,
    pub(crate) onselect: Callback<Locale>,
}

#[function_component]
pub(crate) fn LanguageSelector(props: &Props) -> Html {
    let _l10n = use_ctx::<L10n>();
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
                class="lang-select clickable"
                title={current.label()}
                onclick={on_toggle}
            >
                <flag code={current.flag()} />
            </button>

            if *open {
                <ContextMenu anchor={anchor.clone()} {on_close}>
                    <menu-group>
                        { for Locale::ALL.iter().copied().map(|lang| {
                            let onselect = props.onselect.clone();
                            let open = open.clone();

                            let on_click = Callback::from(move |_| {
                                open.set(false);
                                onselect.emit(lang);
                            });

                            let active = lang == current;

                            html! {
                                <MenuItem {active} onclick={on_click}>
                                    <flag code={lang.flag()} class="menu-glyph" />
                                    <span>{lang.label()}</span>
                                </MenuItem>
                            }
                        }) }
                    </menu-group>
                </ContextMenu>
            }
        </>
    }
}
