use api::{Color, Style};
use yew::prelude::*;

use crate::class;
use crate::components::reset_button;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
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
    /// Drawn as the square tap at the end of a joined field, the colour alone.
    #[prop_or_default]
    pub(crate) tap: bool,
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

/// Shared editor for band and optional text colour, emitting a complete [`Style`]
/// through [`Props::onchange`]. The caller owns persistence and keeps only the
/// fields its entity supports. `auto` supplies the seeded style for list rows;
/// `text=false` hides text-colour editing for band-only entities.
#[function_component]
pub(crate) fn ColorSelect(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();
    let open = use_state_eq(|| false);
    let anchor = use_node_ref();

    let title = props
        .title
        .clone()
        .unwrap_or_else(|| l10n.text("colour-select-open").into());

    let picking = use_state_eq(|| None::<Color>);
    let picking_text = use_state_eq(|| None::<Color>);

    let oncolor = use_callback(
        (props.onchange.clone(), props.style, picking.clone()),
        move |e: Event, (onchange, style, picking)| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            picking.set(None);

            if let Ok(color) = input.value().parse() {
                onchange.emit(Style::new(color, style.text_color));
            }
        },
    );

    let ontextcolor = use_callback(
        (props.onchange.clone(), props.style, picking_text.clone()),
        move |e: Event, (onchange, style, picking)| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            picking.set(None);

            if let Ok(color) = input.value().parse() {
                onchange.emit(Style::new(style.color, color));
            }
        },
    );

    let onpick = use_callback(picking.clone(), |e: InputEvent, picking| {
        let input: web_sys::HtmlInputElement = e.target_unchecked_into();
        picking.set(input.value().parse().ok());
    });

    let onpicktext = use_callback(picking_text.clone(), |e: InputEvent, picking| {
        let input: web_sys::HtmlInputElement = e.target_unchecked_into();
        picking.set(input.value().parse().ok());
    });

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

    let band = picking.unwrap_or_else(|| shown(props.style.color, props.auto.color));
    let band_empty = props.style.color == Color::EMPTY;
    let text_empty = props.style.text_color == Color::EMPTY;
    let text = picking_text.unwrap_or_else(|| shown(props.style.text_color, props.auto.text_color));

    let test = props
        .test
        .clone()
        .unwrap_or_else(|| AttrValue::from("colour-select"));

    html! {
        <>
            <button
                ref={anchor.clone()}
                type="button"
                class={classes!(plinth::class::BUTTON, props.tap.then_some(class::COLOUR_TAP))}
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
                    class={class::SWATCH}
                    style={format!("--port-color: {band};")}
                    aria-hidden="true" />
                if !props.tap {
                    <icon name="swatch" />
                }
            </button>

            if *open {
                <ContextMenu
                    icon="swatch"
                    prompt={props.title.clone()}
                    anchor={anchor.clone()}
                    on_close={{
                        let open = open.clone();
                        let picking = picking.clone();
                        let picking_text = picking_text.clone();
                        Callback::from(move |_: ()| {
                            open.set(false);
                            picking.set(None);
                            picking_text.set(None);
                        })
                    }}
                >
                    <menu-group class={class::COLUMNS}>
                        <menu-label>{l10n.text("config-colour")}</menu-label>
                        <span class={class::SEGMENTED}>
                            <input
                                class={class::INPUT_COLOR}
                                type="color"
                                value={format!("#{:02x}{:02x}{:02x}", band.red(), band.green(), band.blue())}
                                oninput={onpick}
                                onchange={oncolor} />
                            {reset_button(
                                band_empty,
                                None,
                                l10n.text(if band_empty { "colour-none" } else { "colour-clear" }).into(),
                                onclear,
                            )}
                        </span>

                        if props.text {
                            <menu-label>{l10n.text("colour-text")}</menu-label>
                            <span class={class::SEGMENTED}>
                                <input
                                    class={class::INPUT_COLOR}
                                    type="color"
                                    value={format!(
                                        "#{:02x}{:02x}{:02x}",
                                        text.red(),
                                        text.green(),
                                        text.blue()
                                    )}
                                    oninput={onpicktext}
                                    onchange={ontextcolor} />
                                {reset_button(
                                    text_empty,
                                    None,
                                    l10n.text(if text_empty { "colour-none" } else { "colour-clear" }).into(),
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
                            <icon name="dice" class={class::MENU_GLYPH} />
                            <span>{l10n.text("colour-random")}</span>
                        </MenuItem>

                        <MenuItem
                            test="colour-clear-all"
                            title={l10n.text("colour-clear-all")}
                            onclick={onclearall}
                        >
                            <icon name="backspace" class={class::MENU_GLYPH} />
                            <span>{l10n.text("colour-clear-all")}</span>
                        </MenuItem>
                    </menu-group>
                </ContextMenu>
            }
        </>
    }
}
