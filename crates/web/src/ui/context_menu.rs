//! A reusable anchored popover shell. Hosts supply the open state and the body
//! content; this component renders a full-screen click "catcher" plus a fixed
//! popover positioned just below the trigger and clamped to the viewport,
//! revealed only once measured to avoid a first-frame flash.
//!
//! It is rendered into the document body through a portal rather than where it
//! is written. `position: fixed` escapes an ancestor's *overflow*, but not an
//! ancestor's **stacking context** — and a floating window is one, having both a
//! position and a `z-index` of its own. A menu opened from inside a window was
//! therefore painted within that window, so any other window in front of it
//! covered the menu too, however high the menu's own `z-index` was. Under the
//! body it competes with the windows directly, which is what its `z-index` was
//! always written to mean.
//!
//! Contexts still reach the children: a portal moves where a node is *painted*,
//! not where it sits in the component tree.

use web_sys::{Element, HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::error::ErrorSink;
use crate::ui::popover;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) icon: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) prompt: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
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
}

impl Component for ContextMenu {
    type Message = ();
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (errors, _) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect("Expected error sink in context");

        Self {
            menu: NodeRef::default(),
            placed: None,
            errors,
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

        let menu = html! {
            <div class="context-catcher" onclick={Callback::from(move |_| on_close.emit(()))}>
                <div
                    class={classes!("context-menu", props.class.clone())}
                    ref={self.menu.clone()}
                    onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                >
                    if let Some(prompt) = &props.prompt {
                        <div class="context-menu-header">
                            if let Some(ref icon) = props.icon {
                                <span class="item-inline">
                                    <span class={classes!("icon", icon)} />
                                </span>
                            }

                            <span>{prompt}</span>

                            if let Some(ref label) = props.label {
                                <span>
                                    <span class="focus">{label}</span>
                                    <span>{"?"}</span>
                                </span>
                            }
                        </div>
                    }

                    { for props.children.iter() }
                </div>
            </div>
        };

        // Drawn in place if there is somehow no body to portal into: a menu in
        // the wrong stacking order is still a menu, where none at all is a
        // button that does nothing.
        let Some(body) = body() else {
            return menu;
        };

        create_portal(menu, body)
    }
}

fn body() -> Option<Element> {
    Some(web_sys::window()?.document()?.body()?.into())
}
