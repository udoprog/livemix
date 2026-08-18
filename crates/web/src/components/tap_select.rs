use api::Insertion;
use yew::prelude::*;

use crate::components::{Block, ControlAddress, fader_toggle, insertion_toggle, tap_glyph};
use crate::ui::ContextMenu;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The point being read now. The sentinel decodes to the point it behaves
    /// as before it is drawn, so the button never shows a fifth answer.
    pub(crate) current: Insertion,
    /// Whether there are chains for a point to sit either side of, which is the
    /// same question [`insertion_toggle`] and [`fader_toggle`] are told apart
    /// by: four points where the strip has chains, the two fader-relative ones
    /// where it has none.
    #[prop_or(true)]
    pub(crate) effects: bool,
    /// The heading of the menu, which is also what the button is called: it is
    /// the same question asked twice, once as a reading and once as a list.
    pub(crate) prompt: AttrValue,
    /// The sentence explaining the choice, behind the mark in the menu's
    /// heading. Not on the button, for the reason it is not a line of prose in
    /// the menu either; see [`ContextMenu`]'s own `help`.
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<Insertion>,
    /// Which control this button *is*, for the surface to borrow and the
    /// right-click menu to find by walking up from what was pressed.
    ///
    /// The same attribute [`crate::components::Block`] carries, and it is here
    /// for the same reason: a strip's tap point is a control a surface can hold,
    /// and it says so wherever it happens to be drawn. `None` on a form row that
    /// is a setting and nothing a hand reaches for mid-mix — the solo page's.
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    /// What a browser test presses it by. The setting's own key, on the pages
    /// that have one.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Drawn as a strip's block rather than as a form's button: the glyph alone,
    /// tinted by the purpose named here.
    ///
    /// **A strip's rail is one control wide**, so a tap standing in one is its
    /// picture and nothing else — which is what a tap on a strip always was
    /// before it moved into the menu, and what a surface cell still draws. Its
    /// presence is the mode, because what it carries is the only thing that
    /// differs beyond the shape: `meter-tap` is tinted with the analyzer it
    /// reads for, `source-tap` with the routes it decides.
    ///
    /// The menu behind it is the very same menu. That is the whole point of
    /// this being one component: the tap in a form, the tap in a strip's menu
    /// and the tap on its rail are one control drawn at three widths, and a
    /// near-copy is how two of them come to disagree about what the four points
    /// are.
    #[prop_or_default]
    pub(crate) purpose: Option<&'static str>,
}

/// Where a signal is tapped, as the one button saying where it is tapped now.
///
/// **A form row answers with the answer, not with every answer there is.** The
/// four points laid out as a run is what a menu is for: it is a column of four
/// buttons of which three are always wrong, standing permanently in a form whose
/// other rows are one control each, and it grows the form to the width of the
/// longest point's name whether or not anybody is choosing between them. The
/// strip settled this already — its tap is one button wearing the glyph for the
/// point it reads, and the four are behind it — so this is that button, and the
/// menu it opens is the very same one.
///
/// **The button carries its text here where the strip's does not.** A strip's
/// rail is one control wide and a form's control column is not, so the glyph
/// stands alone on the strip and stands beside the point's name in a form. Same
/// widget, same picture, same menu; only the room differs.
#[function_component]
pub(crate) fn TapSelect(props: &Props) -> Html {
    let open = use_state(|| false);
    let anchor = use_node_ref();

    // Which of the points this actually is. `Unknown` is a decoding sentinel
    // rather than a fifth point, and a target with no chains has only the two
    // fader-relative ones, so both are resolved before anything is drawn: the
    // glyph, the label and the point lit in the menu are then one answer rather
    // than three readings of the stored value.
    let current = if props.effects {
        Insertion::from_tap_index(props.current.tap_index())
    } else {
        props.current.to_chain()
    };

    let onclick = {
        let open = open.clone();
        Callback::from(move |_: MouseEvent| open.set(true))
    };

    let on_close = {
        let open = open.clone();
        Callback::from(move |()| open.set(false))
    };

    // Choosing a point closes the menu behind it: the button that opened it is
    // about to show the answer, so leaving the list up would be the same fact
    // stated twice with nothing left to decide.
    let on_change = {
        let open = open.clone();
        let onchange = props.onchange.clone();

        Callback::from(move |insertion: Insertion| {
            open.set(false);
            onchange.emit(insertion);
        })
    };

    // On a rail, the glyph alone on a block; in a form, the button that carries
    // its answer. Same menu either way; see `Props::purpose`.
    let button = match props.purpose {
        Some(purpose) => {
            let mut block = Block::new(purpose, purpose, props.prompt.clone())
                .body(tap_glyph(current))
                .active(*open)
                .anchor(anchor.clone())
                .onclick(onclick);

            if let Some(address) = props.address {
                block = block.address(address);
            }

            block.render()
        }
        // The shape a form already has for this: the buffer size on the clock
        // page is the same button, showing what is set with the rest behind it.
        // See `.btn.value-select`.
        None => html! {
            <button
                ref={anchor.clone()}
                type="button"
                class="btn value-select fill"
                aria-haspopup="menu"
                aria-expanded={open.to_string()}
                data-control={props.address.map(|a| a.to_token())}
                data-test={props.test.clone()}
                title={props.prompt.clone()}
                {onclick}
            >
                {tap_glyph(current)}
                <span class="fill">{current.label()}</span>
                <span class="icon chevron-down" />
            </button>
        },
    };

    html! {
        <>
            {button}

            if *open {
                <ContextMenu
                    // The point it reads *now*, drawn with the same glyph the
                    // button that opened this is wearing and the same one the
                    // button that would move it there wears.
                    glyph={tap_glyph(current)}
                    prompt={props.prompt.clone()}
                    help={props.help.clone()}
                    {anchor}
                    {on_close}
                >
                    if props.effects {
                        {insertion_toggle(current, on_change)}
                    } else {
                        {fader_toggle(current, on_change)}
                    }
                </ContextMenu>
            }
        </>
    }
}
