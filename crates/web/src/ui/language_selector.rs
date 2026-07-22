//! The language picker in the status bar: a flag button that opens a
//! [`ContextMenu`] listing every shipped [`Locale`] by its own name. The labels
//! are endonyms ("English"), so they read the same whatever language the rest of
//! the UI is in and are deliberately not localized.

use yew::prelude::*;

use crate::l10n::{L10n, Locale};
use crate::ui::ContextMenu;

/// The flag CSS classes for a locale, e.g. `("flag", "US")`. Falls back to just
/// `flag` when no flag asset is available.
fn flag_classes(locale: Locale) -> Classes {
    classes!("flag", locale.flag().map(str::to_string))
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) current: Locale,
    pub(crate) onselect: Callback<Locale>,
}

#[function_component]
pub(crate) fn LanguageSelector(props: &Props) -> Html {
    let _l10n = use_context::<L10n>().expect("Expected l10n in context");
    let open = use_state(|| false);
    let anchor = use_node_ref();

    let on_toggle = {
        let open = open.clone();
        Callback::from(move |_| open.set(!*open))
    };

    let on_close = {
        let open = open.clone();
        Callback::from(move |()| open.set(false))
    };

    let current = props.current;

    html! {
        <>
            <button
                ref={anchor.clone()}
                class="lang-select item-inline clickable"
                title={current.label()}
                onclick={on_toggle}
            >
                <span class={flag_classes(current)} />
            </button>

            if *open {
                <ContextMenu anchor={anchor.clone()} {on_close}>
                    <div class="column no-gap">
                        { for Locale::ALL.iter().copied().map(|lang| {
                            let onselect = props.onselect.clone();
                            let open = open.clone();

                            let on_click = Callback::from(move |_| {
                                open.set(false);
                                onselect.emit(lang);
                            });

                            let active = lang == current;

                            html! {
                                <button
                                    class={classes!("lang-option", active.then_some("active"))}
                                    onclick={on_click}
                                >
                                    <span class={flag_classes(lang)} />
                                    <span>{lang.label()}</span>
                                </button>
                            }
                        }) }
                    </div>
                </ContextMenu>
            }
        </>
    }
}
