//! A reusable anchored popover shell. Hosts supply the open state and the body
//! content; this component renders a full-screen click "catcher" plus a fixed
//! popover positioned just below the trigger and clamped to the viewport,
//! revealed only once measured to avoid a first-frame flash.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{Element, HtmlElement, KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::class;
use crate::ctx::link_ctx;
use crate::error::ErrorSink;
use crate::ui::{Help, PortalHost, homes_of, is_typing, popover, refocus_later_with};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) icon: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) glyph: Option<Html>,
    #[prop_or_default]
    pub(crate) prompt: Option<AttrValue>,
    /// Paint the header glyph in the danger colour, for the confirms whose
    /// answer takes something away.
    #[prop_or_default]
    pub(crate) danger: bool,
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) class: Classes,
    /// The handle the suite takes hold of this menu by, set on the `<menu>`
    /// itself so a host needs no wrapper element to carry it.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) anchor: NodeRef,
    /// Keep a window-specific menu inside the window that owns its trigger.
    #[prop_or_default]
    pub(crate) within_window: bool,
    #[prop_or_default]
    pub(crate) at: Option<(f64, f64)>,
    /// Whether opening this covers the page with a click-to-dismiss catcher,
    /// the way every menu on the desk does. A host that wants a popover the
    /// user keeps working around it - open while something else is clicked -
    /// sets this to `false`; Escape still closes it either way.
    #[prop_or(true)]
    pub(crate) modal: bool,
    /// Whether closing puts the hand back where it was when the menu
    /// opened -- the row or button it was opened from -- rather than leaving
    /// it on the page, where a window's own keys do not reach.
    #[prop_or_default]
    pub(crate) restore_focus: bool,
    /// Whether a confirmation should return to the durable row around its
    /// anchor when the menu action that opened it has gone away.
    #[prop_or_default]
    pub(crate) anchor_focus: bool,
    pub(crate) on_close: Callback<()>,
    pub(crate) children: Children,
}

thread_local! {
    /// The menus open now, in the order they opened. Only the last of them,
    /// the one standing in front, walks its rows by the arrows; a menu opened
    /// from inside another would otherwise have both walk at once, and only it
    /// closes on Escape, so a confirm never outlives the menu row anchoring it.
    static OPEN: std::cell::RefCell<Vec<(u64, Callback<()>)>> = const { std::cell::RefCell::new(Vec::new()) };
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Whether `id` is the menu standing in front of every other open one.
fn in_front(id: u64) -> bool {
    OPEN.with(|open| open.borrow().last().map(|(front, _)| *front) == Some(id))
}

fn dismiss_front() {
    let front = OPEN.with(|open| open.borrow().last().map(|(_, dismiss)| dismiss.clone()));

    if let Some(dismiss) = front {
        dismiss.emit(());
    }
}

/// What a key press over an open menu means.
pub(crate) enum Msg {
    Dismiss,
    Walk(i32),
    /// The anchor was not yet in the page when the menu first rendered.
    Place,
}

pub(crate) struct ContextMenu {
    id: u64,
    keydown: Option<Closure<dyn FnMut(KeyboardEvent)>>,
    menu: NodeRef,
    pointer: NodeRef,
    placed: Option<(f64, f64, f64, f64)>,
    window_placement: Option<popover::Placement>,
    homes: Vec<web_sys::Element>,
    anchor_focus: bool,
    home_anchor: Option<NodeRef>,
    waited: bool,
    errors: ErrorSink,
    portal: PortalHost,
}

impl Component for ContextMenu {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (errors, _) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        let (portal, _) = link_ctx::<Self, PortalHost>(ctx.link(), Callback::noop());

        let id = NEXT.with(|next| {
            let id = next.get();
            next.set(id.wrapping_add(1));
            id
        });

        let dismiss = ctx.link().callback(|()| Msg::Dismiss);
        OPEN.with(|open| open.borrow_mut().push((id, dismiss)));

        let keydown = document().map(|document| {
            let link = ctx.link().clone();

            let keydown = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
                let message = match e.key().as_str() {
                    _ if !in_front(id) => return,
                    "Escape" => Msg::Dismiss,
                    _ if is_typing(e.target()) => return,
                    "ArrowDown" => Msg::Walk(1),
                    "ArrowUp" => Msg::Walk(-1),
                    _ => return,
                };

                e.prevent_default();
                link.send_message(message);
            });

            _ = document
                .add_event_listener_with_callback("keydown", keydown.as_ref().unchecked_ref());

            keydown
        });

        let homes = ctx
            .props()
            .restore_focus
            .then(|| document().and_then(|document| document.active_element()))
            .flatten()
            .map(|active| {
                let mut homes = vec![active.clone()];
                homes.extend(
                    active
                        .parent_element()
                        .map(|p| homes_of(&p))
                        .unwrap_or_default(),
                );
                homes
            })
            .unwrap_or_default();

        Self {
            id,
            keydown,
            menu: NodeRef::default(),
            pointer: NodeRef::default(),
            placed: None,
            window_placement: None,
            homes,
            anchor_focus: ctx.props().anchor_focus,
            home_anchor: ctx
                .props()
                .restore_focus
                .then(|| ctx.props().anchor.clone()),
            waited: false,
            errors,
            portal,
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        OPEN.with(|open| open.borrow_mut().retain(|(id, _)| *id != self.id));

        // The anchor is looked up when the hand is put back, not now: a
        // component's element (a `sockel::Button`) is rebuilt by the render
        // that closes this menu, and its `NodeRef` is empty until it binds.
        let anchor = self.home_anchor.clone();
        let anchor_focus = self.anchor_focus;
        let homes = std::mem::take(&mut self.homes);

        if anchor.is_some() || !homes.is_empty() {
            refocus_later_with(move || {
                let anchor_homes = anchor
                    .and_then(|anchor| anchor.cast::<Element>())
                    .map(|anchor| homes_of(&anchor))
                    .unwrap_or_default();

                if anchor_focus && !anchor_homes.is_empty() {
                    anchor_homes
                } else {
                    let mut homes = homes;
                    homes.extend(anchor_homes);
                    homes
                }
            });
        }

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
            Msg::Place => true,
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        let Some(menu) = self.menu.cast::<HtmlElement>() else {
            return;
        };

        let anchor = self
            .pointer
            .cast::<HtmlElement>()
            .or_else(|| ctx.props().anchor.cast::<HtmlElement>());

        let Some(anchor) = anchor else {
            // An anchor that is a component's element is bound after this
            // menu first renders; look again once, so it is not left unplaced.
            if !self.waited {
                self.waited = true;
                ctx.link().send_message(Msg::Place);
            }

            return;
        };

        let rect = menu.get_bounding_client_rect();
        let from = anchor.get_bounding_client_rect();
        let placed = (rect.width(), rect.height(), from.left(), from.top());

        let window_placement = ctx
            .props()
            .within_window
            .then(|| popover::placement_in_window(&anchor, &menu))
            .flatten();
        if self.placed == Some(placed) && self.window_placement == window_placement {
            return;
        }

        self.placed = Some(placed);
        self.window_placement = window_placement;

        let placement = if ctx.props().within_window {
            popover::place_in_window(&anchor, &menu)
        } else {
            popover::place(&anchor, &menu)
        };
        if let Err(e) = placement {
            self.errors.emit(e);
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let on_close = props.on_close.clone();

        let dismiss = {
            let on_close = on_close.clone();

            Callback::from(move |e: MouseEvent| {
                e.stop_propagation();
                on_close.emit(());
            })
        };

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
        let dismiss_key = Callback::from(|e: KeyboardEvent| {
            if e.key() == "Escape" {
                e.prevent_default();
                e.stop_propagation();
                dismiss_front();
            }
        });

        // A menu is often drawn inside what it was opened from, and events
        // bubble to that through the portal, so its presses must not also
        // count as presses on that: a double-click on a lane's menu opening
        // the lane's notes editor, say.
        let keep = Callback::from(|e: MouseEvent| e.stop_propagation());

        let list = html! {
            <menu
                class={classes!(
                    sockel::MenuSurface { width: sockel::MenuWidth::Regular, tight: true, ..Default::default() }.classes(),
                    props.class.clone(),
                )}
                data-test={props.test.clone()}
                ref={self.menu.clone()}
                onclick={keep.clone()}
                ondblclick={keep}
                onkeydown={dismiss_key}
            >
                if let Some(prompt) = &props.prompt {
                    <menu-header>
                        if let Some(glyph) = &props.glyph {
                            {glyph.clone()}
                        } else if let Some(ref icon) = props.icon {
                            <icon
                                name={icon} class={classes!(class::MENU_GLYPH, props.danger.then_some(class::DANGER))}
                            />
                        }

                        <span class={class::MENU_PROMPT}>{prompt}</span>

                        if let Some(ref label) = props.label {
                            <span class={class::MENU_PROMPT}>
                                <span class={class::MENU_FOCUS}>{label}</span>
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
        };

        let menu = html! {
            <>
            <OnStack />
            if let Some((x, y)) = props.at {
                <span
                    ref={self.pointer.clone()}
                    class={class::CONTEXT_ANCHOR}
                    style={format!("left: {x}px; top: {y}px;")} />
            }

            if props.modal {
                <div
                    class={class::CONTEXT_CATCHER}
                    onclick={dismiss}
                    oncontextmenu={dismiss_right}
                    onpointerdown={swallow.clone()}
                    onpointerup={swallow.clone()}
                    onpointermove={swallow}
                >
                    {list}
                </div>
            } else {
                {list}
            }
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

        let Ok(found) =
            menu.query_selector_all(
            "button:not([disabled]):not([aria-disabled='true']), [tabindex]:not(.livemix-disabled):not([aria-disabled='true'])",
        )
        else {
            return;
        };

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
                if identities.contains(&identity) {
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

/// Holds an open menu's place on sockel's overlay stack, so a sockel dialog
/// under it leaves Escape, Tab and presses to the menu.
#[function_component]
fn OnStack() -> Html {
    sockel::use_overlay(true, Callback::noop());
    Html::default()
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}
