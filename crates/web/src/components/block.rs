//! One pressable block, and the run of them that reads as a single control.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::ControlAddress;
use crate::ui::said;

/// One pressable block, and the whole of what one is.
#[derive(Clone)]
pub(crate) struct Block {
    purpose: &'static str,
    test: &'static str,
    title: AttrValue,
    icon: Option<&'static str>,
    body: Html,
    active: bool,
    toggle: bool,
    switched: Option<bool>,
    unavailable: bool,
    onclick: Option<Callback<MouseEvent>>,
    anchor: Option<NodeRef>,
    extra: Option<&'static str>,
    fill: bool,
    named: bool,
    address: Option<ControlAddress>,
    learning: bool,
}

impl Block {
    pub(crate) fn new(
        purpose: &'static str,
        test: &'static str,
        title: impl Into<AttrValue>,
    ) -> Self {
        Self {
            learning: false,
            purpose,
            test,
            title: title.into(),
            icon: None,
            body: Html::default(),
            active: false,
            toggle: false,
            switched: None,
            unavailable: false,
            onclick: None,
            anchor: None,
            extra: None,
            fill: false,
            named: false,
            address: None,
        }
    }

    pub(crate) fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn body(mut self, body: Html) -> Self {
        self.body = body;
        self
    }

    /// Lit, without claiming to be a switch. The removal button uses this: it
    /// stays lit while its prompt is up, which is not the same as being on.
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Lit, and a switch: drawn the same and said aloud as pressed.
    pub(crate) fn pressed(mut self, pressed: bool) -> Self {
        self.active = pressed;
        self.toggle = true;
        self
    }

    /// A switch whose glyph already says whether it is on, so it keeps its
    /// plain ground either way and is only said aloud as pressed.
    pub(crate) fn switched(mut self, on: bool) -> Self {
        self.switched = Some(on);
        self
    }

    pub(crate) fn unavailable(mut self, unavailable: bool) -> Self {
        self.unavailable = unavailable;
        self
    }

    pub(crate) fn onclick(mut self, onclick: Callback<MouseEvent>) -> Self {
        self.onclick = Some(onclick);
        self
    }

    pub(crate) fn anchor(mut self, anchor: NodeRef) -> Self {
        self.anchor = Some(anchor);
        self
    }

    pub(crate) fn extra(mut self, extra: &'static str) -> Self {
        self.extra = Some(extra);
        self
    }

    /// Take whatever the row has left over rather than an equal share of it.
    /// Use the title as the accessible name, for a block whose visible body
    /// is an abbreviation such as "M".
    pub(crate) fn named(mut self) -> Self {
        self.named = true;
        self
    }

    pub(crate) fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Say which control this is, so a right-click on it can be resolved — and
    /// draw it as waiting when it is the one livemix is learning.
    pub(crate) fn address(mut self, address: ControlAddress, global: &Global) -> Self {
        self.address = Some(address);
        self.learning = *global.midi_learn().borrow() == Some(address);
        self
    }

    pub(crate) fn render(self) -> Html {
        let Self {
            purpose,
            test,
            title,
            icon,
            body,
            active,
            toggle,
            switched,
            unavailable,
            onclick,
            anchor,
            extra,
            fill,
            named,
            address,
            learning,
        } = self;

        let pressable = onclick.is_some() && !unavailable;

        // A greyed block keeps its title so a pointer resting on it is told
        // why, which means it also has to stop answering the press itself
        // rather than leaving that to the stylesheet.
        let onclick = onclick.filter(|_| pressable);

        let onkeydown = pressable.then(crate::ui::press);

        html! {
            <block
                ref={anchor.unwrap_or_default()}
                class={classes!(
                    purpose,
                    extra,
                    fill.then_some(class::FILL),
                    active.then_some(class::ACTIVE),
                    unavailable.then_some(class::UNAVAILABLE),
                    learning.then_some(class::LEARNING),
                )}
                data-test={test}
                data-control={address.map(|a| a.to_string())}
                data-learning={learning.then(|| said(true))}
                role={pressable.then_some("button")}
                tabindex={pressable.then_some("0")}
                aria-pressed={toggle.then_some(active).or(switched).map(said)}
                aria-disabled={unavailable.then(|| said(true))}
                aria-label={named.then(|| title.clone())}
                {title}
                {onclick}
                {onkeydown}
            >
                if let Some(icon) = icon {
                    <icon name={icon} class={class::BLOCK_GLYPH} />
                }
                {body}
            </block>
        }
    }
}

/// A run of blocks welded into one control: shared edges, and a corner radius
/// only where the run itself turns.
pub(crate) fn block_row(blocks: impl IntoIterator<Item = Block>) -> Html {
    block_row_of(blocks, Classes::new())
}

/// The same, sized to its own content rather than split evenly, for a run
/// standing inside a context menu.
pub(crate) fn menu_row(blocks: impl IntoIterator<Item = Block>) -> Html {
    block_row_of(blocks, classes!(class::MENU_ROW))
}

/// The same, gathered in the middle rather than started from its edge, for a
/// run short enough that a left edge reads as a stray, such as a strip's lone
/// polarity switch.
pub(crate) fn menu_row_middle(blocks: impl IntoIterator<Item = Block>) -> Html {
    block_row_of(blocks, classes!(class::MENU_ROW, class::MENU_ROW_MIDDLE))
}

pub(crate) fn block_row_of(blocks: impl IntoIterator<Item = Block>, class: Classes) -> Html {
    let blocks = blocks.into_iter().map(Block::render).collect::<Vec<_>>();

    if blocks.is_empty() {
        return Html::default();
    }

    html! {
        <block-row class={classes!(class::SEGMENTED, class)}>{for blocks}</block-row>
    }
}

#[cfg(test)]
mod tests {
    use yew::Html;
    use yew::virtual_dom::VNode;

    use super::Block;

    fn aria_disabled(html: Html) -> Option<String> {
        let VNode::VTag(tag) = html else {
            panic!("a block renders its own tag");
        };

        tag.attributes
            .iter()
            .find(|&(key, _)| key == "aria-disabled")
            .map(|(_, value)| value.to_owned())
    }

    /// **An unavailable block says so on the element, not only in its class.**
    /// A browser test presses a block by finding it enabled, and a stylesheet
    /// alone cannot answer that; the class only ever greyed the block out.
    #[test]
    fn an_unavailable_block_carries_aria_disabled() {
        let html = Block::new("rewind", "rewind", "title")
            .unavailable(true)
            .render();
        assert_eq!(aria_disabled(html).as_deref(), Some("true"));
    }

    /// The counterpart: a block that can be pressed carries no `aria-disabled`
    /// at all, rather than a written `"false"` a reader might mistake for a
    /// deliberate answer.
    #[test]
    fn an_available_block_carries_no_aria_disabled() {
        let html = Block::new("rewind", "rewind", "title").render();
        assert_eq!(aria_disabled(html), None);
    }
}
