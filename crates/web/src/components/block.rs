//! One pressable block, and the row that holds a run of them.
//!
//! Lifted out of [`crate::components::Strip`], which is where it was written and
//! where the argument for it is made: every button on a strip is the same
//! object, differing only in a colour and a glyph, so the geometry is stated
//! once and each button says only what it is for. It lives here now because the
//! control surface draws the same buttons for controls it has borrowed, and a
//! second copy of that geometry is precisely the nine-ways-to-drift problem this
//! type was made to end.

use yew::prelude::*;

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
    /// Which control this button *is*, for the right-click menu to find by
    /// walking up from whatever was pressed.
    ///
    /// One attribute here answers for every button on a strip at once, which is
    /// the reason the menu is delegated from the root rather than wired per
    /// control: a button added later is addressable by saying what it is, not by
    /// being remembered in a list somewhere else.
    address: Option<ControlAddress>,
}

impl Block {
    pub(crate) fn new(
        purpose: &'static str,
        test: &'static str,
        title: impl Into<AttrValue>,
    ) -> Self {
        Self {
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

    /// Say which control this is, so a right-click on it can be resolved.
    pub(crate) fn address(mut self, address: ControlAddress) -> Self {
        self.address = Some(address);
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
            address,
        } = self;

        html! {
            <block
                ref={anchor.unwrap_or_default()}
                class={classes!(
                    purpose,
                    extra,
                    active.then_some("active"),
                    unavailable.then_some("unavailable"),
                )}
                data-test={test}
                data-control={address.map(|a| a.to_token())}
                aria-pressed={toggle.then(|| active.to_string())}
                {title}
                {onclick}
            >
                if let Some(icon) = icon {
                    <span class={classes!("icon", icon)} />
                }
                {body}
            </block>
        }
    }
}

/// A run of blocks across one line of a strip.
///
/// Every row on a strip is the same row: the blocks in it share the width
/// between them, whether there are two of them or one. It is a row even for a
/// single block so that a strip carrying one is exactly as tall there as a
/// strip carrying two, which is the whole reason a run of strips can be read
/// across at all.
pub(crate) fn row(blocks: impl IntoIterator<Item = Block>) -> Html {
    let blocks = blocks.into_iter().map(Block::render).collect::<Vec<_>>();

    if blocks.is_empty() {
        return Html::default();
    }

    html! {
        <row>{for blocks}</row>
    }
}
