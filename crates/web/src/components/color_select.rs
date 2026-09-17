//! **The one way a colour is chosen, wherever a colour is chosen.**
//!
//! A trigger that opens the colour editor: the entity's band and (where the
//! entity carries one) the colour its name is written in, side by side in one
//! popover, with the roll of a whole style and the way back to no colour at
//! all. Nothing else in the interface accepts a colour directly -- a list row
//! opens this, a settings window embeds this, and both end at the same
//! [`Style`] handed to [`Props::onchange`].
//!
//! The caller keeps the entity's own write path. The component emits the whole
//! style it now stands for; a caller whose entity carries only a band (a mixer,
//! a surface) stores the band and lets the rest go, and one that stores both
//! stores both. Nothing here knows where the value ends up.
//!
//! Usage, from a settings row:
//!
//! ```text
//! <ColorSelect
//!     style={entity.style}
//!     onchange={link.callback(Msg::SetStyle)}
//!     title={l10n.text("config-colour-title")} />
//! ```
//!
//! and from a list row, where a colour used to sit inline:
//!
//! ```text
//! <ColorSelect
//!     style={entity.style}
//!     auto={Style::seeded(entity.id.as_u64())}
//!     text=false
//!     onchange={link.callback(move |style| Msg::Recolor(id, style))} />
//! ```

use api::{Color, Style};
use yew::prelude::*;

use crate::components::reset_button;
use crate::ctx::use_ctx;
use crate::l10n::L10n;
use crate::ui::{ContextMenu, MenuItem, random_u64};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The colours the entity carries now.
    pub(crate) style: Style,
    /// What the entity wears before anyone chose: emitted back on the first
    /// pick so the native picker opens on the colour that is showing rather
    /// than on black.
    #[prop_or(Style::EMPTY)]
    pub(crate) auto: Style,
    /// Whether the entity carries a text colour at all. Mixers and surfaces
    /// have only a band; everything else has both.
    #[prop_or(true)]
    pub(crate) text: bool,
    /// The whole new style, after a pick, a roll, or a clear. Callers whose
    /// entity carries one colour of the two keep that one.
    pub(crate) onchange: Callback<Style>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

/// The colour the native picker opens on when nothing has been chosen and the
/// caller has no answer of its own. It has to open on *something*, and black is
/// what `<input type="color">` falls back to on its own.
const UNCHOSEN: Color = Color::new(0, 0, 0, 0xff);

/// The colour actually showing for one half of a [`Style`]: what was chosen,
/// or what the desk chose, or black to open the picker on.
fn shown(chosen: Color, auto: Color) -> Color {
    if chosen != Color::EMPTY {
        return chosen;
    }

    if auto != Color::EMPTY { auto } else { UNCHOSEN }
}

/// The unified colour editor: a trigger, and the popover it opens.
#[function_component]
pub(crate) fn ColorSelect(props: &Props) -> Html {
    let l10n = use_ctx::<L10n>();
    let open = use_state_eq(|| false);
    let anchor = use_node_ref();

    let title = props
        .title
        .clone()
        .unwrap_or_else(|| l10n.text("colour-select-open"));

    let oncolor = use_callback(
        (props.onchange.clone(), props.style),
        move |e: Event, (onchange, style)| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();

            if let Ok(color) = input.value().parse() {
                onchange.emit(Style::new(color, style.text_color));
            }
        },
    );

    let ontextcolor = use_callback(
        (props.onchange.clone(), props.style),
        move |e: Event, (onchange, style)| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();

            if let Ok(color) = input.value().parse() {
                onchange.emit(Style::new(style.color, color));
            }
        },
    );

    let onroll = use_callback(props.onchange.clone(), move |_: MouseEvent, onchange| {
        onchange.emit(Style::seeded(random_u64()))
    });

    let onclear = use_callback(
        (props.onchange.clone(), props.style),
        move |_: MouseEvent, (onchange, style)| {
            onchange.emit(Style::new(Color::EMPTY, style.text_color))
        },
    );

    let oncleartext = use_callback(
        (props.onchange.clone(), props.style),
        move |_: MouseEvent, (onchange, style)| {
            onchange.emit(Style::new(style.color, Color::EMPTY))
        },
    );

    let onclearall = use_callback(props.onchange.clone(), move |_: MouseEvent, onchange| {
        onchange.emit(Style::EMPTY)
    });

    let band = shown(props.style.color, props.auto.color);
    let band_empty = props.style.color == Color::EMPTY;
    let text_empty = props.style.text_color == Color::EMPTY;
    let text = shown(props.style.text_color, props.auto.text_color);

    let test = props
        .test
        .clone()
        .unwrap_or_else(|| AttrValue::from("colour-select"));

    html! {
        <>
            <button
                ref={anchor.clone()}
                type="button"
                class="btn"
                data-test={test.clone()}
                aria-haspopup="menu"
                aria-expanded={crate::ui::said(*open)}
                {title}
                onclick={{
                    let open = open.clone();
                    Callback::from(move |_: MouseEvent| open.set(true))
                }}
            >
                <span
                    class="swatch"
                    style={format!("--port-color: {band};")}
                    aria-hidden="true" />
                <icon name="swatch" />
            </button>

            if *open {
                <ContextMenu
                    icon="swatch"
                    prompt={props.title.clone()}
                    anchor={anchor.clone()}
                    on_close={{
                        let open = open.clone();
                        Callback::from(move |_: ()| open.set(false))
                    }}
                >
                    <menu-group class="columns">
                        <menu-label>{l10n.text("config-colour")}</menu-label>
                        <span class="segmented">
                            <input
                                class="input-color"
                                type="color"
                                value={format!("#{:02x}{:02x}{:02x}", band.red(), band.green(), band.blue())}
                                onchange={oncolor} />
                            {reset_button(
                                band_empty,
                                None,
                                l10n.text(if band_empty { "colour-none" } else { "colour-clear" }),
                                onclear,
                            )}
                        </span>

                        if props.text {
                            <menu-label>{l10n.text("colour-text")}</menu-label>
                            <span class="segmented">
                                <input
                                    class="input-color"
                                    type="color"
                                    value={format!(
                                        "#{:02x}{:02x}{:02x}",
                                        text.red(),
                                        text.green(),
                                        text.blue()
                                    )}
                                    onchange={ontextcolor} />
                                {reset_button(
                                    text_empty,
                                    None,
                                    l10n.text(if text_empty { "colour-none" } else { "colour-clear" }),
                                    oncleartext,
                                )}
                            </span>
                        }
                    </menu-group>

                    <separator />

                    <menu-group>
                        <MenuItem
                            test="colour-roll"
                            title={l10n.text("colour-random")}
                            onclick={onroll}
                        >
                            <icon name="dice" class="menu-glyph" />
                            <span>{l10n.text("colour-random")}</span>
                        </MenuItem>

                        <MenuItem
                            test="colour-clear-all"
                            title={l10n.text("colour-clear-all")}
                            onclick={onclearall}
                        >
                            <icon name="backspace" class="menu-glyph" />
                            <span>{l10n.text("colour-clear-all")}</span>
                        </MenuItem>
                    </menu-group>
                </ContextMenu>
            }
        </>
    }
}
