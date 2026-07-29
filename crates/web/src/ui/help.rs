//! The marks that sit beside a label and say something on hover: what a setting
//! does, why a value will not be accepted, and why one cannot be saved.
//!
//! A dialog that states every setting's rationale underneath it is read once
//! and skipped over ever after, and the prose is what pushes the controls apart
//! in the meantime. The sentence is therefore kept a hover away from the label
//! it explains rather than set permanently under the control it applies to.
//!
//! The three are one component with a different tint and glyph each, for the
//! reason a strip's buttons are one `Block`: what they *are* is a mark against
//! something with a sentence behind it, and drawing that twice is two of them
//! drifting apart. What differs is the only thing that should — whether the
//! sentence is an explanation, a refusal, or a question about who wins.

use web_sys::HtmlElement;
use yew::prelude::*;

use crate::error::ErrorSink;
use crate::ui::{PortalHost, popover};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The sentence to show, already translated: a hint is as often composed
    /// from the model as it is looked up by key.
    pub(crate) text: AttrValue,
}

/// What a mark is saying, which decides how loudly it says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An explanation of the control beside it. Dimmed: one sits in nearly
    /// every label, and a column of bright marks would compete with them.
    Help,
    /// What is in the field cannot be stored. Not dimmed — a refusal nobody
    /// notices is a field that quietly forgets what was typed into it.
    Mistake,
    /// What is stored moved while this was being typed. Its own kind rather
    /// than a second `Mistake`, because nothing here is wrong: there are two
    /// answers and the question is which of them wins.
    Conflict,
}

impl Kind {
    fn class(self) -> &'static str {
        match self {
            Kind::Help => "form-help",
            Kind::Mistake => "form-mistake",
            Kind::Conflict => "form-conflict",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Kind::Help => "question-mark-circle",
            Kind::Mistake => "exclamation-triangle",
            Kind::Conflict => "exclamation-circle",
        }
    }

    /// What a screen reader is told this is. An explanation is an aside; the
    /// other two are reports about the state of what is being edited.
    fn role(self) -> &'static str {
        match self {
            Kind::Help => "note",
            Kind::Mistake | Kind::Conflict => "status",
        }
    }
}

#[derive(Properties, PartialEq)]
struct MarkProps {
    text: AttrValue,
    kind: Kind,
}

pub(crate) enum Msg {
    /// The pointer entered or left the trigger.
    Hover(bool),
    /// The trigger gained or lost focus, which is how it is opened without a
    /// pointer, and how it is opened and dismissed by touch.
    Focus(bool),
}

struct Mark {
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
    portal: PortalHost,
}

impl Mark {
    /// Pointer and keyboard open it independently, so a bubble opened by
    /// tabbing to the mark does not close because the pointer happened to pass
    /// over it and leave again.
    fn open(&self) -> bool {
        self.hover || self.focus
    }

    /// The bubble, drawn through the [`PortalHost`] rather than beside the mark.
    ///
    /// A bubble clamped past the edge of the window it belongs to would
    /// otherwise be painted underneath whatever window is in front of that one;
    /// see `PortalHost` for why. The placement is unaffected either way:
    /// `popover::place` writes its coordinates onto the bubble's own style, so
    /// none of them are inherited from where the bubble sits.
    fn bubble(&self, text: &AttrValue, kind: Kind) -> Html {
        if !self.open() {
            return Html::default();
        }

        let bubble = html! {
            <span
                class={classes!("form-help-bubble", format!("{}-bubble", kind.class()))}
                ref={self.bubble.clone()}
            >
                {text.clone()}
            </span>
        };

        self.portal.draw(bubble)
    }
}

impl Component for Mark {
    type Message = Msg;
    type Properties = MarkProps;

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
            anchor: NodeRef::default(),
            bubble: NodeRef::default(),
            hover: false,
            focus: false,
            placed: None,
            errors,
            portal,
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
        let MarkProps { text, kind } = ctx.props();
        let kind = *kind;

        html! {
            <span
                class={kind.class()}
                ref={self.anchor.clone()}
                tabindex="0"
                role={kind.role()}
                // The bubble is the only description there is, so it is what a
                // screen reader is given rather than the word "help".
                aria-label={text.clone()}
                onmouseenter={link.callback(|_: MouseEvent| Msg::Hover(true))}
                onmouseleave={link.callback(|_: MouseEvent| Msg::Hover(false))}
                onfocus={link.callback(|_: FocusEvent| Msg::Focus(true))}
                onblur={link.callback(|_: FocusEvent| Msg::Focus(false))}
            >
                <span class={classes!("icon", kind.icon())} />
                {self.bubble(text, kind)}
            </span>
        }
    }
}

/// The explanation behind a label: a question mark that says what a setting
/// does.
#[function_component]
pub(crate) fn Help(props: &Props) -> Html {
    html! { <Mark kind={Kind::Help} text={props.text.clone()} /> }
}

/// Why what is in a field will not be accepted.
#[function_component]
pub(crate) fn Mistake(props: &Props) -> Html {
    html! { <Mark kind={Kind::Mistake} text={props.text.clone()} /> }
}

/// That what is stored moved underneath an edit in progress. What to do about
/// it is a pair of buttons beside this rather than anything in the bubble: a
/// bubble is a hover away and cannot be pressed.
#[function_component]
pub(crate) fn Conflict(props: &Props) -> Html {
    html! { <Mark kind={Kind::Conflict} text={props.text.clone()} /> }
}
