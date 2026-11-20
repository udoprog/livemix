//! One press in a menu, drawn as a glyph alone or as a glyph with its word.

use yew::prelude::*;

use crate::class;
use crate::ui::MenuItem;

/// **One row of a menu.** A run of these with no label is the glyph bar over a
/// menu - see `components/strip.rs`'s `glyph_bar` and `DESIGN.md`, Menus -
/// a row that keeps its word (`label`) is a list entry further down instead.
pub(crate) struct MenuRow {
    test: &'static str,
    icon: &'static str,
    title: AttrValue,
    label: Option<AttrValue>,
    onclick: Callback<MouseEvent>,
    disabled: bool,
    busy: bool,
    active: bool,
    pressed: Option<bool>,
    chosen: Option<bool>,
    danger: bool,
    opens: bool,
    anchor: Option<NodeRef>,
}

impl MenuRow {
    pub(crate) fn new(
        test: &'static str,
        icon: &'static str,
        title: impl Into<AttrValue>,
        label: impl Into<AttrValue>,
        onclick: Callback<MouseEvent>,
    ) -> Self {
        Self::glyph(test, icon, title, onclick).label(label)
    }

    /// **A row that is its glyph and its hint alone.** The presses that stand
    /// together as a bar over a menu, where a word beside each would be one
    /// label per already-familiar glyph.
    pub(crate) fn glyph(
        test: &'static str,
        icon: &'static str,
        title: impl Into<AttrValue>,
        onclick: Callback<MouseEvent>,
    ) -> Self {
        Self {
            test,
            icon,
            title: title.into(),
            label: None,
            onclick,
            disabled: false,
            busy: false,
            active: false,
            pressed: None,
            chosen: None,
            danger: false,
            opens: false,
            anchor: None,
        }
    }

    /// The word beside the glyph, for a row that is not in the bar.
    pub(crate) fn label(mut self, label: impl Into<AttrValue>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// A side with no answer is drawn and dimmed rather than left out, so the
    /// menu is the same shape from one strip to the next.
    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    /// Lit: the state this row stands for is the one in force.
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// **A row that is a switch rather than a press.** It wears whether it is
    /// on in the colour, the way a lit row does, and says so to a reader who
    /// cannot see the colour as well -- which a row standing for a state, as
    /// against a row standing for the choice in force, has to do.
    pub(crate) fn toggle(mut self, on: bool) -> Self {
        self.active = on;
        self.pressed = Some(on);
        self
    }

    /// **A row that is one answer of several.** Lit when it is the answer in
    /// force, with a radio mark so a reader sees the rows are alternatives.
    pub(crate) fn choice(mut self, chosen: bool) -> Self {
        self.active = chosen;
        self.chosen = Some(chosen);
        self
    }

    /// The one press in a menu that cannot be pressed again to undo it. It is
    /// said in the colour rather than as a fill, this still being a row of a
    /// list; see `.sockel-menu-item.sockel-danger`.
    pub(crate) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// The row opens a menu of its own rather than doing the thing itself, so
    /// a reader is told there is more behind it before pressing.
    pub(crate) fn opens(mut self) -> Self {
        self.opens = true;
        self
    }

    /// Where a prompt opened by this row stands.
    pub(crate) fn anchor(mut self, anchor: NodeRef) -> Self {
        self.anchor = Some(anchor);
        self
    }

    pub(crate) fn render(self) -> Html {
        let Self {
            test,
            icon,
            title,
            label,
            onclick,
            disabled,
            busy,
            active,
            pressed,
            chosen,
            danger,
            opens,
            anchor,
        } = self;

        html! {
            <MenuItem
                class={classes!((pressed.is_some() || chosen.is_some()).then_some(class::SWITCHED))}
                node_ref={anchor.unwrap_or_default()}
                {active}
                {danger}
                {disabled}
                {busy}
                {pressed}
                {opens}
                {test}
                {title}
                {onclick}
            >
                <icon
                    name={icon} class={classes!(class::MENU_GLYPH, label.is_none().then_some(class::ALONE), danger.then_some(class::DANGER), busy.then_some(class::LIBRARY_SPINNER))}
                    aria-hidden="true"
                />
                if let Some(label) = label {
                    <span class={class::FILL}>{label}</span>
                }
                if let Some(on) = pressed {
                    <span class={classes!(class::SWITCH_BOX, class::MENU_SWITCH, on.then_some(class::ON))} aria-hidden="true">
                        if on {
                            <icon name="check" class={class::SWITCH_CHECK_ICON} />
                        }
                    </span>
                } else if let Some(on) = chosen {
                    <span class={classes!(class::SWITCH_BOX, class::MENU_SWITCH, class::MENU_RADIO, on.then_some(class::ON))} aria-hidden="true" />
                }
            </MenuItem>
        }
    }
}
