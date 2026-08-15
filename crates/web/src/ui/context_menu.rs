//! A reusable anchored popover shell. Hosts supply the open state and the body
//! content; this component renders a full-screen click "catcher" plus a fixed
//! popover positioned just below the trigger and clamped to the viewport,
//! revealed only once measured to avoid a first-frame flash.
//!
//! It is drawn through the [`PortalHost`] rather than where it is written; see
//! there for why, and for what a menu painted inside a window looks like.

use web_sys::{HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::error::ErrorSink;
use crate::ui::{Help, PortalHost, popover};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) icon: Option<AttrValue>,
    /// A glyph to head the menu with in place of [`Self::icon`], for a menu
    /// whose subject is drawn by something other than the icon set: a tap
    /// point, which has four glyphs of its own. Takes precedence, since a host
    /// passing a picture has already answered the question `icon` asks.
    #[prop_or_default]
    pub(crate) glyph: Option<Html>,
    #[prop_or_default]
    pub(crate) prompt: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
    /// What the menu is for, a hover away from its heading.
    ///
    /// Set into the header rather than laid out as a line of prose above the
    /// controls, because a popover is sized by what is in it: a sentence
    /// explaining a row of buttons is several times wider than the buttons, so
    /// it is the explanation that decides how wide the menu is and the controls
    /// end up strung across it. See [`Help`] for the same argument made about a
    /// form.
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    /// Extra classes for the popover itself (e.g. to widen it for a host that
    /// knows its content needs more room).
    #[prop_or_default]
    pub(crate) class: Classes,
    /// The trigger element to position against. The host wires this `NodeRef` to
    /// the exact element it wants the popover anchored to, measured directly, so
    /// positioning never depends on event targets (unreliable under Yew's
    /// delegated dispatch) or DOM selectors.
    pub(crate) anchor: NodeRef,
    /// Invoked when the backdrop is clicked, so the host can close the menu.
    pub(crate) on_close: Callback<()>,
    /// Popover content.
    pub(crate) children: Children,
}

pub(crate) struct ContextMenu {
    /// The popover element, measured after render to clamp it on-screen.
    menu: NodeRef,
    /// The popover's `(width, height)` at its last placement. Compared after each
    /// render to decide whether to re-place: positioning is driven entirely by
    /// the body's own size, so a change here is the only thing that can shift it.
    placed: Option<(f64, f64)>,
    errors: ErrorSink,
    portal: PortalHost,
}

impl Component for ContextMenu {
    type Message = ();
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (errors, _) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect("Expected error sink in context");

        let (portal, _) = ctx
            .link()
            .context::<PortalHost>(Callback::noop())
            .expect("Expected portal host in context");

        Self {
            menu: NodeRef::default(),
            placed: None,
            errors,
            portal,
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        let Some(menu) = self.menu.cast::<HtmlElement>() else {
            return;
        };

        let Some(anchor) = ctx.props().anchor.cast::<HtmlElement>() else {
            return;
        };

        let rect = menu.get_bounding_client_rect();
        let size = (rect.width(), rect.height());

        // Re-place only when the body's size changes: on open, or when its
        // content grows/shrinks. Position is what `place` itself writes, so
        // comparing size (not position) avoids a re-place feedback loop while
        // still catching every reshape.
        if self.placed == Some(size) {
            return;
        }

        self.placed = Some(size);

        if let Err(e) = popover::place(&anchor, &menu) {
            self.errors.emit(e);
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let on_close = props.on_close.clone();

        // **The catcher swallows the whole gesture, not only the click.**
        //
        // A menu is rendered inside whatever opened it, so every event that
        // reaches the catcher goes on to bubble into that thing — and the press
        // that dismisses a menu is exactly the press that must not do anything
        // else. A take's menu is the case that shows it: the catcher lies over
        // the window, so clicking anywhere to close it landed a `pointerdown` on
        // the take underneath and started dragging it, and the ruler never saw
        // the press at all, so the playhead could not be moved while a menu was
        // up. Neither could the menu be closed, since the drag redrew it.
        //
        // Answered here rather than by moving each menu out of its opener: an
        // overlay that lets presses through is not an overlay, and every menu in
        // the application is built from this one.
        let dismiss = {
            let on_close = on_close.clone();

            Callback::from(move |e: MouseEvent| {
                e.stop_propagation();
                on_close.emit(());
            })
        };

        // A right-click outside a menu closes it rather than opening a second
        // one under the first.
        let dismiss_right = Callback::from(move |e: MouseEvent| {
            e.prevent_default();
            e.stop_propagation();
            on_close.emit(());
        });

        let swallow = Callback::from(|e: PointerEvent| e.stop_propagation());

        let menu = html! {
            <div
                class="context-catcher"
                onclick={dismiss}
                oncontextmenu={dismiss_right}
                onpointerdown={swallow.clone()}
                onpointerup={swallow.clone()}
                onpointermove={swallow}
            >
                <div
                    class={classes!("context-menu", props.class.clone())}
                    ref={self.menu.clone()}
                    onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                >
                    if let Some(prompt) = &props.prompt {
                        <div class="context-menu-header">
                            // Straight into the header, which is already a centred
                            // row that sizes the glyphs on it; the span that used
                            // to wrap each of these was a row nested in a row.
                            if let Some(glyph) = &props.glyph {
                                {glyph.clone()}
                            } else if let Some(ref icon) = props.icon {
                                <span class={classes!("icon", icon)} />
                            }

                            <span>{prompt}</span>

                            if let Some(ref label) = props.label {
                                <span>
                                    <span class="focus">{label}</span>
                                    <span>{"?"}</span>
                                </span>
                            }

                            if let Some(ref help) = props.help {
                                <Help text={help.clone()} />
                            }
                        </div>
                    }

                    { for props.children.iter() }
                </div>
            </div>
        };

        self.portal.draw(menu)
    }
}
