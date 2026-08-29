//! A reusable anchored popover shell. Hosts supply the open state and the body
//! content; this component renders a full-screen click "catcher" plus a fixed
//! popover positioned just below the trigger and clamped to the viewport,
//! revealed only once measured to avoid a first-frame flash.
//!
//! **The box is a `<menu>`, and what goes in one is elements.** A run of rows is
//! a `<menu-group>`; a row is a `<button class="menu-item">`, still a button
//! because that is what [`ContextMenu::walk`] moves focus through and what
//! answers Enter without a handler of its own; the name over a run is a
//! `<menu-label>`; a sentence among the rows rather than one of them — a cost, an
//! empty state, a warning — is a `<menu-note>`; a division between two runs is a
//! `<separator />`, which draws nothing where it lands first, last, or beside
//! another, so a section that comes and goes can carry its own; a row's
//! annotation at the far end of its line is a `<menu-hint>`. Argued out in `style/_context_menu.scss` — the list is repeated
//! here so that writing a menu body does not begin with reading a stylesheet.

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
    #[prop_or_default]
    pub(crate) glyph: Option<Html>,
    #[prop_or_default]
    pub(crate) prompt: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) anchor: NodeRef,
    #[prop_or_default]
    pub(crate) at: Option<(f64, f64)>,
    pub(crate) on_close: Callback<()>,
    pub(crate) children: Children,
}

/// What a key press over an open menu means.
pub(crate) enum Msg {
    Dismiss,
    Walk(i32),
}

pub(crate) struct ContextMenu {
    keydown: Option<Closure<dyn FnMut(KeyboardEvent)>>,
    menu: NodeRef,
    pointer: NodeRef,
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
                .and_then(|element| element.closest("menu").ok().flatten())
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
                <menu
                    class={props.class.clone()}
                    ref={self.menu.clone()}
                    onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                >
                    if let Some(prompt) = &props.prompt {
                        <menu-header>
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
                        </menu-header>
                    }

                    { for props.children.iter() }
                </menu>
            </div>
            </>
        };

        self.portal.draw(menu)
    }
}

impl ContextMenu {
    /// Move focus by `by` rows through what the menu holds.
    fn walk(&self, by: i32) {
        let Some(menu) = self.menu.cast::<Element>() else {
            return;
        };

        let Ok(found) = menu.query_selector_all("button:not([disabled]), [tabindex]") else {
            return;
        };

        // **A `menu-identity` is one stop, not four.** The arrows move between
        // the menu's *answers*; what a row carries beside its answer — the
        // colour picker, the way to send it somewhere else, the bin — is reached
        // with Tab. That is the division every other menu on the desktop draws,
        // and without it one press of Down in the windows menu moved a quarter
        // of a row: four presses to pass one mixer, three of them landing on
        // things nobody was arrowing towards.
        //
        // Only `menu-identity`, and that is the whole of the rule rather than a
        // first case. Everything else in a menu that holds several focusable
        // things holds several *answers* — a segmented control, the run of
        // sources a sidechain can key off, the widgets a control can wear, the
        // two halves of a session's row — and every one of those is somewhere
        // the arrows should stop. A `menu-identity` is the one shape that is a
        // single answer with operations attached to it.
        let mut rows = Vec::new();
        let mut identities: Vec<Element> = Vec::new();

        for n in 0..found.length() {
            let Some(row) = found
                .get(n)
                .and_then(|node| node.dyn_into::<Element>().ok())
            else {
                continue;
            };

            if let Ok(Some(identity)) = row.closest("menu-identity") {
                if identities.iter().any(|seen| *seen == identity) {
                    continue;
                }

                identities.push(identity);
            }

            rows.push(row);
        }

        let count = rows.len() as i32;

        if count == 0 {
            return;
        }

        let focused = document()
            .and_then(|document| document.active_element())
            .and_then(|active| rows.iter().position(|row| *row == active));

        let to = match focused {
            Some(at) => (at as i32 + by).rem_euclid(count),
            None if by > 0 => 0,
            None => count - 1,
        };

        if let Some(row) = rows
            .get(to as usize)
            .and_then(|row| row.clone().dyn_into::<HtmlElement>().ok())
        {
            _ = row.focus();
        }
    }
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

/// Whether the press landed in something a key is being typed into.
fn typing(e: &KeyboardEvent) -> bool {
    let Some(target) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
        return false;
    };

    matches!(target.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
}
