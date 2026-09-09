//! The related-things toolbar: the run of square glyphs at the top of a
//! settings window, standing for the windows most nearly about the thing being
//! edited.
//!
//! The strip's context menu already says what is related to a strip - the links
//! in and out of it, the feeds and sends around it, the rules and the stored
//! payload. A settings window is another way of looking at the same thing, so
//! it offers the same destinations: as a row of squares, drawn here once and
//! populated by whoever is editing. What a button names is settled by the
//! window that stands it, not by this row.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::ui::press;

/// One square on the toolbar: what it wears, what hovering says, and what a
/// press does. `test` names it to the browser tests, the way every other press
/// on the page is named.
#[derive(Clone, PartialEq)]
pub(crate) struct RelatedItem {
    pub(crate) test: &'static str,
    pub(crate) icon: &'static str,
    /// What hovering and focusing say, naming the window a press opens.
    pub(crate) tooltip: AttrValue,
    pub(crate) onpress: Callback<MouseEvent>,
}

/// **A run of squares, each one a window away.** The row is drawn empty when
/// nothing is related: a settings window for a thing with no destinations has
/// nothing to offer, and a bare rule where there is nothing to press says less
/// than nothing.
#[function_component]
pub(crate) fn RelatedToolbar(props: &RelatedToolbarProps) -> Html {
    if props.items.is_empty() {
        return Html::default();
    }

    html! {
        <div class="related-toolbar" role="toolbar" aria-label={props.label.clone()}>
            {for props.items.iter().map(|item| {
                let onpress = item.onpress.clone();

                html! {
                    <button
                        type="button"
                        class="btn related-button"
                        data-test={item.test}
                        title={item.tooltip.clone()}
                        aria-label={item.tooltip.clone()}
                        onclick={onpress}
                        onkeydown={press()}
                    >
                        <icon name={item.icon} />
                    </button>
                }
            })}
        </div>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct RelatedToolbarProps {
    /// The squares, in the order they stand.
    pub(crate) items: Vec<RelatedItem>,
    /// What the row as a whole says, for a reader wading past it.
    #[prop_or_default]
    pub(crate) label: AttrValue,
}
