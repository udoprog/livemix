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
//!
//! # When a button wears text
//!
//! There is one rule and one judgement.
//!
//! The rule: a button that opens a menu wears its name and a caret after it.
//! What is inside a menu cannot be guessed from a glyph, so the name says
//! which menu it is and the caret says that a press opens one rather than
//! doing something. Every menu in the band wears both, so a reader stops
//! checking.
//!
//! Whether any other button wears text is a judgement made per button, on
//! purpose, and not a rule to derive. Traffic's `Raw MIDI` and `Follow`
//! toggles wear their names; the mixer's and the surface's pencils stand
//! bare. Both are allowed, and whoever stands the next one decides it for
//! that button rather than by copying its neighbour.
//!
//! A button showing words is named to a reader by those words. A bare one is
//! named by its tooltip, which is the only name it has.
//!
//! # What a state looks like
//!
//! `pressed` wears the lit ground every control on this desk wears when it is
//! on, so that "on" is one picture rather than one per widget. `disabled` dims
//! the button and withholds the press. Each reads clearly against a plain
//! square and against the other.
//!
//! `danger` is set by nothing that reaches this row: the one item asking for
//! it is drawn as a menu row instead. It is also a trap for whoever stands the
//! first one here, because `[aria-pressed]` outranks `.btn-danger` and the lit
//! ground defaults to the primary colour -- so an armed danger square would
//! drop the one colour on this desk that means a thing cannot be undone. A
//! square wanting both should reach for the `.active` class, which lights a
//! block in its own colour.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::ui::{press, said};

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
            icon: "",
            tooltip: AttrValue::default(),
            onpress: Callback::noop(),
            pressed: None,
            danger: false,
            disabled: false,
            label: None,
            opens: false,
            busy: false,
            node_ref: NodeRef::default(),
        }
    }
}

/// **A run of squares, each one a window away or a toggle of the window's
/// own.** The row is drawn empty when nothing is related: a settings window
/// for a thing with no destinations has nothing to offer, and a bare rule
/// where there is nothing to press says less than nothing.
///
/// The row is the window's chrome, not its content, and is drawn as a band
/// carrying on the ground of the title bar above it, with a rule under it
/// dividing chrome from what the window is actually showing. What each press
/// does is the window's to say; this is only the shape they stand in.
///
/// The band and the title bar are one row of chrome and share one scale:
/// `$bar-control` squares, `$bar-gap` between and around them, `$text-bar`
/// words. Smaller than the page's own controls on purpose, so the chrome reads
/// as chrome rather than as the first line of the page under it.
///
/// A window's page is drawn inside the window body's padding, so the band has
/// to reach back out to the window's frame to sit flush against the title. How
/// far back that is differs with what the page pads itself by, so the frame
/// states it: `--window-bleed`, set on `.window-body` and raised again by a
/// page that pads itself. A page that scrolls its own content cannot be
/// reached out of at all, since a scroller clips what leaves it on the side it
/// cannot scroll towards; a control surface is the one of those, and the body
/// hands it the padding to bleed against instead of keeping it.
///
/// For the same reason the row belongs to the window rather than to whatever
/// the window is showing, it stands above the settings window's rail of page
/// names rather than inside the page beside it.
/// **Where a row of buttons actually stands.** A window's chrome leaves one
/// band of menus above the page, and hands the page a place inside it; a page
/// given that place portals its buttons there instead of standing a second
/// band of its own directly under the chrome's. Every menu in both bands
/// belongs to the same window, so one band is what they were always describing.
///
/// Default where there is no such band -- a page standing alone, or a row that
/// is a page's own layout rather than the window's chrome -- and the row then
/// draws its band exactly as it did before. That is what lets the windows move
/// across one at a time.
///
/// [`BarHost::Nowhere`] is the third case: a page standing alone that should
/// still show nothing, which is what a demo is.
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
/// or portals it into the window's.
fn related_button(item: &RelatedItem) -> Html {
    let live = !item.disabled;
    let onpress = item.onpress.clone();

    // A button that shows words is named by them. Naming it by its tooltip
    // instead would leave the name a reader can see out of the name a reader
    // is told, so somebody driving by voice could not ask for the button in
    // front of them. A bare glyph has no words to be named by and keeps the
    // tooltip as its name, and so does one whose label came through empty.
    let named = item
        .label
        .as_ref()
        .is_some_and(|label| !label.trim().is_empty());

    html! {
        <button
            ref={item.node_ref.clone()}
            type="button"
            class={classes!(
                "btn",
                "related-button",
                item.label.is_some().then_some("related-labelled"),
                item.danger.then_some("btn-danger"),
                item.disabled.then_some("disabled"),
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
            <icon name={item.icon} class={classes!(item.busy.then_some("action-spinner"))} />
            if let Some(label) = item.label.clone() {
                <span
                    class="related-label"
                    data-test={format!("{}-label", item.test)}
                >
                    {label}
                </span>
            }
            if item.opens {
                <icon name="chevron-down" class="related-caret" aria-hidden="true" />
            }
        </button>
    }
}

#[function_component]
pub(crate) fn RelatedToolbar(props: &RelatedToolbarProps) -> Html {
    if props.items.is_empty() && props.slot.is_none() {
        return Html::default();
    }

    let buttons = props.items.iter().map(related_button).collect::<Html>();

    match &props.host {
        BarHost::Band(host) => create_portal(buttons, host.clone()),
        BarHost::Nowhere => Html::default(),
        BarHost::Own => html! {
            <div class="related-toolbar" role="toolbar" aria-label={props.label.clone()}>
                {props.slot.clone()}
                {buttons}
            </div>
        },
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct RelatedToolbarProps {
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
