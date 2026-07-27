//! The explanation behind a form label: a question mark that says what a
//! setting does, on hover.
//!
//! A dialog that states every setting's rationale underneath it is read once
//! and skipped over ever after, and the prose is what pushes the controls apart
//! in the meantime. The sentence is therefore kept a hover away from the label
//! it explains rather than set permanently under the control it applies to.

use web_sys::{Element, HtmlElement};
use yew::prelude::*;

use crate::error::ErrorSink;
use crate::ui::popover;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The sentence to show, already translated: a hint is as often composed
    /// from the model as it is looked up by key.
    pub(crate) text: AttrValue,
}

pub(crate) enum Msg {
    /// The pointer entered or left the trigger.
    Hover(bool),
    /// The trigger gained or lost focus, which is how it is opened without a
    /// pointer, and how it is opened and dismissed by touch.
    Focus(bool),
}

pub(crate) struct Help {
    /// The trigger, measured directly so placement never depends on event
    /// targets, which are unreliable under Yew's delegated dispatch.
    anchor: NodeRef,
    bubble: NodeRef,
    hover: bool,
    focus: bool,
    /// The bubble's `(width, height)` at its last placement, compared after
    /// each render to decide whether to re-place. Position is what `place`
    /// itself writes, so comparing size avoids a re-place feedback loop.
    placed: Option<(f64, f64)>,
    errors: ErrorSink,
}

impl Help {
    /// Pointer and keyboard open it independently, so a bubble opened by
    /// tabbing to the mark does not close because the pointer happened to pass
    /// over it and leave again.
    fn open(&self) -> bool {
        self.hover || self.focus
    }

    /// The bubble, rendered into the document body rather than beside the mark.
    ///
    /// Same reason [`crate::ui::ContextMenu`] is portaled: `position: fixed`
    /// escapes an ancestor's overflow but not its *stacking context*, and a
    /// floating window is one. A bubble clamped past the edge of the window it
    /// belongs to would otherwise be painted underneath whatever window is in
    /// front of that one, however high its own `z-index`.
    ///
    /// The placement is unaffected: `popover::place` writes its coordinates onto
    /// the bubble's own style, so nothing about them is inherited from where the
    /// bubble used to sit.
    fn bubble(&self, text: &AttrValue) -> Html {
        if !self.open() {
            return Html::default();
        }

        let bubble = html! {
            <span class="form-help-bubble" ref={self.bubble.clone()}>
                {text.clone()}
            </span>
        };

        // Drawn in place if there is somehow no body to portal into; see
        // `ContextMenu`.
        let Some(body) = body() else {
            return bubble;
        };

        create_portal(bubble, body)
    }
}

fn body() -> Option<Element> {
    Some(web_sys::window()?.document()?.body()?.into())
}

impl Component for Help {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (errors, _) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect("Expected error sink in context");

        Self {
            anchor: NodeRef::default(),
            bubble: NodeRef::default(),
            hover: false,
            focus: false,
            placed: None,
            errors,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        let was = self.open();

        match msg {
            Msg::Hover(hover) => self.hover = hover,
            Msg::Focus(focus) => self.focus = focus,
        }

        was != self.open()
    }

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        // A closed bubble has no size to remember, and forgetting it here is
        // what makes the next opening place itself again.
        if !self.open() {
            self.placed = None;
            return;
        }

        let Some(bubble) = self.bubble.cast::<HtmlElement>() else {
            return;
        };

        let Some(anchor) = self.anchor.cast::<HtmlElement>() else {
            return;
        };

        let rect = bubble.get_bounding_client_rect();
        let size = (rect.width(), rect.height());

        if self.placed == Some(size) {
            return;
        }

        self.placed = Some(size);

        if let Err(e) = popover::place(&anchor, &bubble) {
            self.errors.emit(e);
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let text = &ctx.props().text;

        html! {
            <span
                class="form-help"
                ref={self.anchor.clone()}
                tabindex="0"
                role="note"
                // The bubble is the only description there is, so it is what a
                // screen reader is given rather than the word "help".
                aria-label={text.clone()}
                onmouseenter={link.callback(|_: MouseEvent| Msg::Hover(true))}
                onmouseleave={link.callback(|_: MouseEvent| Msg::Hover(false))}
                onfocus={link.callback(|_: FocusEvent| Msg::Focus(true))}
                onblur={link.callback(|_: FocusEvent| Msg::Focus(false))}
            >
                <span class="icon question-mark-circle" />
                {self.bubble(text)}
            </span>
        }
    }
}
