//! A reusable anchored popover shell. Hosts supply the open state and the body
//! content; this component renders a full-screen click "catcher" plus a fixed
//! popover positioned just below the trigger and clamped to the viewport,
//! revealed only once measured to avoid a first-frame flash.
//!
//! It is drawn through the [`PortalHost`] rather than where it is written; see
//! there for why, and for what a menu painted inside a window looks like.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{Element, HtmlElement, KeyboardEvent, MouseEvent};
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
    ///
    /// Ignored when [`Self::at`] is given, which is the answer for a menu that
    /// was asked for by pointing rather than by pressing a button.
    #[prop_or_default]
    pub(crate) anchor: NodeRef,
    /// Where the pointer was, in viewport coordinates, for a menu opened by a
    /// right-click rather than by a button.
    ///
    /// **A menu asked for by pointing opens where the pointer is**, which is the
    /// only place it is certain to be both visible and near what was aimed at.
    /// Anchored to the thing it is about instead, it opens against that thing's
    /// *layout* box — and a take on a scrolled timeline has a box running far off
    /// the side of the window, so the menu was placed against an edge nowhere
    /// near the screen and clamped into a corner, or off it.
    ///
    /// Drawn as a zero-size marker here rather than as a second way of placing a
    /// popover, so [`popover::place`] stays the one function that keeps every
    /// popover in the application on screen.
    #[prop_or_default]
    pub(crate) at: Option<(f64, f64)>,
    /// Invoked when the backdrop is clicked, so the host can close the menu.
    pub(crate) on_close: Callback<()>,
    /// Popover content.
    pub(crate) children: Children,
}

/// What a key press over an open menu means.
///
/// **On the document, not on the menu.** A menu is opened by pressing a button,
/// and that button keeps focus — nothing inside the popover has it, and nothing
/// in the application puts it there, so a handler on the popover would answer to
/// a key nobody can press. Which is the same argument the plugin editor's own
/// listener makes; see `components::plugins`.
pub(crate) enum Msg {
    /// Escape, which closes it. The one gesture every popover in every
    /// application answers, and the only one that works when the pointer has
    /// wandered off the menu — the backdrop closes a menu by being *clicked*,
    /// so a reader who opened one by accident had to click to be rid of it.
    Dismiss,
    /// Down or up, which walks the rows.
    Walk(i32),
}

pub(crate) struct ContextMenu {
    /// The document listener, held only so it outlives its registration:
    /// dropping it detaches the callback the browser holds.
    keydown: Option<Closure<dyn FnMut(KeyboardEvent)>>,
    /// The popover element, measured after render to clamp it on-screen.
    menu: NodeRef,
    /// The zero-size marker standing where the pointer was, for a menu opened by
    /// pointing; see [`Props::at`].
    pointer: NodeRef,
    /// What the last placement was worked out from: the popover's own
    /// `(width, height)`, and where the anchor was.
    ///
    /// Compared after each render to decide whether to re-place. The popover's
    /// *position* is deliberately not in it — that is what `place` itself writes,
    /// so comparing it would be a re-place feedback loop — but the anchor's is,
    /// since nothing here moves that and a menu whose subject has moved under it
    /// is a menu pointing at the wrong thing. It is also what lets one menu be
    /// re-aimed at a new point without being torn down and built again.
    placed: Option<(f64, f64, f64, f64)>,
    errors: ErrorSink,
    portal: PortalHost,
}

impl Component for ContextMenu {
    type Message = Msg;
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

        // Registered for as long as the menu is on screen, which is the whole of
        // its life: a `ContextMenu` is built when one opens and dropped when it
        // closes, so there is no state here saying whether to listen.
        let keydown = document().map(|document| {
            let link = ctx.link().clone();

            let keydown = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
                let message = match e.key().as_str() {
                    "Escape" => Msg::Dismiss,
                    // **Not while something is being typed into.** A menu can
                    // hold a field — the grid a lane is snapped to is a run of
                    // stops and a number — and in one the arrows are the
                    // caret's, or the field's own step. Escape still closes,
                    // because a menu put up by accident has to go away whatever
                    // has focus in it.
                    _ if typing(&e) => return,
                    "ArrowDown" => Msg::Walk(1),
                    "ArrowUp" => Msg::Walk(-1),
                    _ => return,
                };

                // The arrows would otherwise scroll the page out from under the
                // menu, and Escape is not the browser's while one is up.
                e.prevent_default();
                link.send_message(message);
            });

            _ = document
                .add_event_listener_with_callback("keydown", keydown.as_ref().unchecked_ref());

            keydown
        });

        Self {
            keydown,
            menu: NodeRef::default(),
            pointer: NodeRef::default(),
            placed: None,
            errors,
            portal,
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        let (Some(keydown), Some(document)) = (self.keydown.take(), document()) else {
            return;
        };

        _ = document
            .remove_event_listener_with_callback("keydown", keydown.as_ref().unchecked_ref());
    }

    fn update(&mut self, ctx: &Context<Self>, message: Msg) -> bool {
        match message {
            Msg::Dismiss => {
                ctx.props().on_close.emit(());
                false
            }
            Msg::Walk(by) => {
                self.walk(by);
                false
            }
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        let Some(menu) = self.menu.cast::<HtmlElement>() else {
            return;
        };

        // The marker where the pointer was, when there is one: a menu asked for
        // by pointing is placed against the point rather than against whatever it
        // is about; see [`Props::at`].
        let anchor = self
            .pointer
            .cast::<HtmlElement>()
            .or_else(|| ctx.props().anchor.cast::<HtmlElement>());

        let Some(anchor) = anchor else {
            return;
        };

        let rect = menu.get_bounding_client_rect();
        let from = anchor.get_bounding_client_rect();
        let placed = (rect.width(), rect.height(), from.left(), from.top());

        // Re-place when the body reshapes or the anchor moves, and not otherwise;
        // see [`Self::placed`].
        if self.placed == Some(placed) {
            return;
        }

        self.placed = Some(placed);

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

        // **A second right-click is the browser's.** The press that opened this
        // suppressed the browser's own menu; the next one closes this and is then
        // let through, so the way to reach the page's own menu over anything at
        // all is to ask twice. That is the rule `components::control_menu` states
        // for controls, and it is here so it holds for every menu in the
        // application rather than for the one that thought of it.
        //
        // `stop_propagation` all the same: the press must not reach whatever this
        // menu was opened from, which would answer it by opening itself again.
        //
        // **But only on the backdrop. A press inside the menu leaves it
        // standing**, and reaches the document untouched. Everything a menu
        // holds is still what it is — the strip's trim, balance, polarity and
        // tap point live in one now, and every one of them is a control a
        // surface can borrow by being right-clicked where it lives
        // (`components::ControlMenu`, a listener on the document above the root
        // Yew delegates from, so stopping the event here would stop it reaching
        // that listener too). Closing on the way past made that gesture a menu
        // that takes itself down under the hand: what was being aimed at is gone
        // by the time the control's own menu is answered, and going back for the
        // next control is the whole walk again. Two stacked popovers is the
        // price, and it is the smaller one — the second closes onto the first,
        // which is where the hand already was.
        let dismiss_right = Callback::from(move |e: MouseEvent| {
            let inside = e
                .target()
                .and_then(|target| target.dyn_into::<Element>().ok())
                .and_then(|element| element.closest(".context-menu").ok().flatten())
                .is_some();

            if inside {
                return;
            }

            e.stop_propagation();
            on_close.emit(());
        });

        let swallow = Callback::from(|e: PointerEvent| e.stop_propagation());

        let menu = html! {
            <>
            // A zero-size marker where the pointer was, so a menu asked for by
            // pointing is still placed by the one function that places every
            // popover in the application and clamps it to the viewport the same
            // way. `popover::place` measures an element, and this is the smallest
            // honest one.
            if let Some((x, y)) = props.at {
                <span
                    ref={self.pointer.clone()}
                    class="context-anchor"
                    style={format!("left: {x}px; top: {y}px;")} />
            }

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
            </>
        };

        self.portal.draw(menu)
    }
}

impl ContextMenu {
    /// Move focus by `by` rows through what the menu holds.
    ///
    /// **The rows are whatever is in it that can be pressed**, asked of the DOM
    /// rather than of a list this keeps: a menu's body is its host's, and every
    /// one of them is different — a run of blocks, a column of choices, a form.
    /// A list built here would be one more thing each host had to remember to
    /// state, and a menu whose rows it did not know about is a menu the arrows
    /// walk past.
    ///
    /// From the row that has focus, or from the end the press came from when
    /// nothing in the menu does — which is what makes the first Down land on the
    /// first row and the first Up on the last.
    fn walk(&self, by: i32) {
        let Some(menu) = self.menu.cast::<Element>() else {
            return;
        };

        let Ok(rows) = menu.query_selector_all("button:not([disabled]), [tabindex]") else {
            return;
        };

        let count = rows.length() as i32;

        if count == 0 {
            return;
        }

        let focused = document()
            .and_then(|document| document.active_element())
            .and_then(|active| (0..count).find(|n| rows.get(*n as u32).as_ref() == Some(&active)));

        let to = match focused {
            Some(at) => (at + by).rem_euclid(count),
            None if by > 0 => 0,
            None => count - 1,
        };

        if let Some(row) = rows
            .get(to as u32)
            .and_then(|n| n.dyn_into::<HtmlElement>().ok())
        {
            _ = row.focus();
        }
    }
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

/// Whether the press landed in something a key is being typed into.
///
/// Asked of what the press reached rather than of what has focus, since they are
/// the same thing for a keystroke and the target is what the event already
/// carries.
fn typing(e: &KeyboardEvent) -> bool {
    let Some(target) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
        return false;
    };

    matches!(target.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
}
