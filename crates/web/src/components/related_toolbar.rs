use web_sys::MouseEvent;
use yew::prelude::*;

use crate::class;
use crate::ui::{press, said};

/// Shared window-toolbar buttons. Menus require a name and caret; other labels
/// are chosen per button. Visible text is the accessible name, falling back to
/// the tooltip for bare glyphs. Pressed buttons share the app's lit state.
///
/// No current toolbar item uses `danger`. Before adding one, account for
/// `[aria-pressed]` overriding `.btn-danger`; `.active` preserves its own colour.
#[derive(Clone, PartialEq)]
pub(crate) struct RelatedItem {
    pub(crate) test: &'static str,
    pub(crate) class: Classes,
    pub(crate) icon: &'static str,
    /// What hovering and focusing say, naming the window a press opens.
    pub(crate) tooltip: AttrValue,
    pub(crate) onpress: Callback<MouseEvent>,
    /// Whether this square is a toggle standing pressed, rather than a plain
    /// press onto another window. `None` for the latter, so it wears no
    /// `aria-pressed` at all instead of a toggle stuck at "off".
    pub(crate) pressed: Option<bool>,
    /// Whether this square wears the app's one danger tone, for a press that
    /// removes or discards something rather than merely opening a window.
    pub(crate) danger: bool,
    /// Whether the press is withheld -- a guard elsewhere in the app made
    /// this square's action unsafe right now, but it still says why.
    pub(crate) disabled: bool,
    /// Text the button carries beside its glyph, which widens it past a
    /// square. A menu always carries one; anything else carries one only by
    /// the per-button judgement the module doc describes. The text is named
    /// to the tests as `<test>-label`, so a test reads the words rather than
    /// the whole button.
    pub(crate) label: Option<AttrValue>,
    /// A count standing after the label, such as how many things want
    /// attention behind the press.
    pub(crate) badge: Option<AttrValue>,
    /// Whether the press opens a menu rather than doing the thing itself. The
    /// button then wears a caret after its name, and says so to assistive
    /// technology as `aria-haspopup`.
    pub(crate) opens: bool,
    /// Whether work the square stands for is under way, which turns its glyph.
    pub(crate) busy: bool,
    /// Where a popover the press arms -- a [`Confirm`](super::Confirm) --
    /// anchors itself. Unused by a plain press.
    pub(crate) node_ref: NodeRef,
}

/// A plain press onto another window: not a toggle, not dangerous, never
/// withheld. Every caller that only ever meant this spreads it in with
/// `..Default::default()`.
impl Default for RelatedItem {
    fn default() -> Self {
        Self {
            test: "",
            class: Classes::new(),
            icon: "",
            tooltip: AttrValue::default(),
            onpress: Callback::noop(),
            pressed: None,
            danger: false,
            disabled: false,
            label: None,
            badge: None,
            opens: false,
            busy: false,
            node_ref: NodeRef::default(),
        }
    }
}

/// Toolbar placement: portal into the window's stable chrome host, draw a
/// standalone band by default, or suppress it for demos with [`BarHost::Nowhere`].
/// Chrome shares the titlebar's `$bar-control`, `$bar-gap` and `$font-size-menu` scale.
#[derive(Clone, Default, PartialEq)]
pub(crate) enum BarHost {
    /// A band of the row's own, drawn where the page stands alone.
    #[default]
    Own,
    /// The band a window's chrome is offering its page.
    Band(web_sys::Element),
    /// No band and no buttons: the manual's demos, which are pictures of a
    /// page rather than of a window, and whose menus would act on the picture
    /// rather than on the reader's own desk.
    Nowhere,
}

/// One square, drawn the same whether the row stands it in a band of its own
/// or portals it into the window's. Visible labels supply accessible names so
/// voice commands match the text; bare or empty labels use the tooltip.
fn related_button(item: &RelatedItem, windowed: bool) -> Html {
    let live = !item.disabled;
    let onpress = item.onpress.clone();

    let named = item
        .label
        .as_ref()
        .is_some_and(|label| !label.trim().is_empty());

    html! {
        <button
            ref={item.node_ref.clone()}
            type="button"
            class={classes!(
                plinth::class::BUTTON,
                class::RELATED_BUTTON,
                item.class.clone(),
                item.label.is_some().then_some(class::RELATED_LABELLED),
                windowed.then_some(class::WINDOWED),
                item.danger.then_some(plinth::class::DANGER),
                item.disabled.then_some(class::DISABLED),
            )}
            aria-disabled={item.disabled.then(|| said(true))}
            data-test={item.test}
            title={item.tooltip.clone()}
            aria-label={(!named).then(|| item.tooltip.clone())}
            aria-pressed={item.pressed.map(said)}
            aria-haspopup={item.opens.then_some(AttrValue::from("menu"))}
            aria-busy={item.busy.then(|| said(true))}
            onclick={live.then_some(onpress)}
            onkeydown={live.then(press)}
        >
            <icon name={if item.busy { "arrow-path" } else { item.icon }} class={classes!(item.busy.then_some(class::ACTION_SPINNER))} />
            if let Some(label) = item.label.clone() {
                <span
                    class={class::RELATED_LABEL}
                    data-test={format!("{}-label", item.test)}
                >
                    {label}
                </span>
            }
            if let Some(badge) = item.badge.clone() {
                <span class={class::RELATED_BADGE} data-test={format!("{}-badge", item.test)}>{badge}</span>
            }
            if item.opens {
                <icon name="chevron-down" class={class::RELATED_CARET} aria-hidden="true" />
            }
        </button>
    }
}

#[function_component]
pub(crate) fn RelatedToolbar(props: &RelatedToolbarProps) -> Html {
    if props.items.is_empty() && props.slot.is_none() {
        return Html::default();
    }

    let windowed = props.windowed || matches!(props.host, BarHost::Band(_));
    let buttons = props
        .items
        .iter()
        .map(|item| related_button(item, windowed))
        .collect::<Html>();

    match &props.host {
        BarHost::Band(host) => create_portal(buttons, host.clone()),
        BarHost::Nowhere => Html::default(),
        BarHost::Own => html! {
            <div class={classes!(class::RELATED_TOOLBAR, props.windowed.then_some(class::WINDOWED))} role="toolbar" aria-label={props.label.clone()}>
                {props.slot.clone()}
                {buttons}
            </div>
        },
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct RelatedToolbarProps {
    /// Whether this is the band of a window's chrome, which is thinner than a
    /// page's own and draws nothing while its menus are empty.
    #[prop_or_default]
    pub(crate) windowed: bool,
    /// The squares, in the order they stand.
    pub(crate) items: Vec<RelatedItem>,
    /// What the row as a whole says, for a reader wading past it.
    #[prop_or_default]
    pub(crate) label: AttrValue,
    /// Where these buttons stand, when it is not a band of this row's own.
    /// See [`BarHost`].
    #[prop_or_default]
    pub(crate) host: BarHost,
    /// A place inside this row for buttons drawn somewhere else: what a
    /// window's chrome leaves for its page's menus, so they stand in the
    /// window's band. It comes before the items.
    #[prop_or_default]
    pub(crate) slot: Option<Html>,
}
