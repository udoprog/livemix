//! One pressable block, and the row that holds a run of them.
//!
//! Lifted out of [`crate::components::Strip`], which is where it was written and
//! where the argument for it is made: every button on a strip is the same
//! object, differing only in a colour and a glyph, so the geometry is stated
//! once and each button says only what it is for. It lives here now because the
//! control surface draws the same buttons for controls it has borrowed, and a
//! second copy of that geometry is precisely the nine-ways-to-drift problem this
//! type was made to end.

use web_sys::{KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::ControlAddress;

/// One pressable block, and the whole of what one is.
///
/// Every button is the same object: a block an input tall, centred, rounded, and
/// tinted by what it does. What differs between the config button, the mute, the
/// removal and the rest is a colour and a glyph, so that is all each one states:
/// the `purpose` class is what the stylesheet tints from, and the shape is
/// written once. Ten separate elements said the same geometry ten times and
/// could disagree about it in nine ways.
pub(crate) struct Block {
    /// The class the stylesheet tints and the reader tells them apart by.
    purpose: &'static str,
    /// The `data-test` a browser test finds it with. The class would do, but a
    /// class is a styling decision and can be restyled out from under a test.
    test: &'static str,
    title: AttrValue,
    /// The glyph, for a button whose whole label is one. `None` for the three
    /// that spell themselves out: mute, solo, and FX with its count.
    icon: Option<&'static str>,
    /// Whatever is inside it, for the buttons that are not a bare glyph.
    body: Html,
    /// Lit, because what it switches is on.
    active: bool,
    /// Whether being lit means being *pressed*, which is a narrower thing: a
    /// button that switches something says so to a screen reader, and one that
    /// opens a window or arms a prompt does not, however it is drawn.
    toggle: bool,
    /// Present but with nothing to act on, so drawn and not pressable.
    unavailable: bool,
    /// Pressed only when there is something behind it. Absent for the marker
    /// that is only ever read.
    onclick: Option<Callback<MouseEvent>>,
    /// Set when the block itself needs holding onto: the removal prompt hangs
    /// off its own button.
    anchor: Option<NodeRef>,
    /// A class beyond the purpose and the states above, for the one button
    /// whose glyph carries its own colour.
    extra: Option<&'static str>,
    /// Takes whatever the row has left over, rather than an equal share of it.
    ///
    /// A row of blocks divides the line between them, which is right on a strip
    /// where every block is a glyph: eight squares across a channel. It is wrong
    /// the moment one of them carries a *name* — the name is as long as it is,
    /// and the glyph beside it is a square whatever happens, so a half each puts
    /// a two-word name in a box it has to be clipped into while the caret next
    /// to it sits in four times the room it needs. See `row`, where the two
    /// sizings meet.
    fill: bool,
    /// Which control this button *is*, for the right-click menu to find by
    /// walking up from whatever was pressed.
    ///
    /// One attribute here answers for every button on a strip at once, which is
    /// the reason the menu is delegated from the root rather than wired per
    /// control: a button added later is addressable by saying what it is, not by
    /// being remembered in a list somewhere else.
    address: Option<ControlAddress>,
    /// Whether this is the control livemix is waiting to learn a mapping onto.
    /// See [`Block::address`], which is the only thing that sets it.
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
    ///
    /// For the blocks that carry a name: what is beside them keeps the square
    /// every icon-only button in the application is, and this takes the rest.
    pub(crate) fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Say which control this is, so a right-click on it can be resolved — and
    /// draw it as waiting when it is the one livemix is learning.
    ///
    /// **The model is asked here rather than by the caller**, because the two
    /// answers have to come from one place: the block that says which control it
    /// is is exactly the block that has to pulse, and a caller passing the
    /// second separately is a caller that can pass a stale one. The cost is a
    /// borrow and a comparison of two `Copy` values per addressed block, which
    /// is nothing beside what a strip already does per render.
    ///
    /// The *other* half is the caller's and cannot be taken from it: a block is
    /// drawn by whatever component is rendering, and a component that does not
    /// watch [`Global::on_midi_learn`] will not be rendering when this changes.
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
///
/// Every row on a strip is the same row: the blocks in it share the width
/// between them, whether there are two of them or one. It is a row even for a
/// single block so that a strip carrying one is exactly as tall there as a
/// strip carrying two, which is the whole reason a run of strips can be read
/// across at all.
///
/// **Unless one of them says it fills** ([`Block::fill`]), and then the run is
/// sized by what its blocks hold instead: the ones that are a bare glyph keep
/// the square width every icon-only button in the application has, and the ones
/// with a name in them take the rest. Which of the two a row is is decided by
/// what is *in* it rather than by the caller saying so, because it is a fact
/// about the row's contents either way — see `row:has(> block.fill)` in
/// `style/_controls.scss`.
pub(crate) fn row(blocks: impl IntoIterator<Item = Block>) -> Html {
    let blocks = blocks.into_iter().map(Block::render).collect::<Vec<_>>();

    if blocks.is_empty() {
        return Html::default();
    }

    html! {
        <row>{for blocks}</row>
    }
}
