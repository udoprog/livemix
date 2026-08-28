//! One pressable block, and the row that holds a run of them.

use web_sys::{KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::ControlAddress;

/// One pressable block, and the whole of what one is.
pub(crate) struct Block {
    purpose: &'static str,
    test: &'static str,
    title: AttrValue,
    icon: Option<&'static str>,
    body: Html,
    active: bool,
    toggle: bool,
    unavailable: bool,
    onclick: Option<Callback<MouseEvent>>,
    anchor: Option<NodeRef>,
    extra: Option<&'static str>,
    fill: bool,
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
            unavailable: false,
            onclick: None,
            anchor: None,
            extra: None,
            fill: false,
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
            unavailable,
            onclick,
            anchor,
            extra,
            fill,
            address,
            learning,
        } = self;

        // **A block that can be pressed is reachable by a hand that has no
        // pointer.** It is a `<block>` rather than a `<button>` because a strip
        // is laid out by what its elements *are* — a row of blocks divides its
        // line between them — and a `<button>` brings a browser's own box with
        // it. What it does not bring is the rest of what a button is: the tab
        // order, Enter and Space, and a name for what an assistive technology is
        // looking at. That is this.
        //
        // Only where there is something to press. A block drawn `unavailable` is
        // one side of a pair kept so that one strip's menu is the same shape as
        // the next's, and a stop in the tab order that answers nothing is worse
        // than no stop at all.
        let pressable = onclick.is_some() && !unavailable;

        let onkeydown = onclick.as_ref().filter(|_| pressable).map(|onclick| {
            let onclick = onclick.clone();

            Callback::from(move |e: KeyboardEvent| {
                if !matches!(e.key().as_str(), "Enter" | " ") {
                    return;
                }

                // Space scrolls the page and Enter is a form's submit, neither
                // of which is what pressing a fader's mute means.
                e.prevent_default();

                if let Ok(click) = MouseEvent::new("click") {
                    onclick.emit(click);
                }
            })
        });

        html! {
            <block
                ref={anchor.unwrap_or_default()}
                class={classes!(
                    purpose,
                    extra,
                    fill.then_some("fill"),
                    active.then_some("active"),
                    unavailable.then_some("unavailable"),
                    learning.then_some("learning"),
                )}
                data-test={test}
                data-control={address.map(|a| a.to_string())}
                data-learning={learning.then(|| "true".to_string())}
                role={pressable.then_some("button")}
                tabindex={pressable.then_some("0")}
                aria-pressed={toggle.then(|| active.to_string())}
                {title}
                {onclick}
                {onkeydown}
            >
                if let Some(icon) = icon {
                    <span class={classes!("icon", icon)} />
                }
                {body}
            </block>
        }
    }
}

/// A run of blocks across one line.
pub(crate) fn row(blocks: impl IntoIterator<Item = Block>) -> Html {
    let blocks = blocks.into_iter().map(Block::render).collect::<Vec<_>>();

    if blocks.is_empty() {
        return Html::default();
    }

    html! {
        <row>{for blocks}</row>
    }
}
