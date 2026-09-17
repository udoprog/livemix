//! The marks that sit beside a label and say something on hover: what a setting
//! does, why a value will not be accepted, and why one cannot be saved.

use web_sys::HtmlElement;
use yew::prelude::*;

use crate::ctx::link_ctx;
use crate::error::ErrorSink;
use crate::ui::{PortalHost, popover};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) text: AttrValue,
}

/// What a mark is saying, which decides how loudly it says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Help,
    Mistake,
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
    Hover(bool),
    Focus(bool),
}

struct Mark {
    anchor: NodeRef,
    bubble: NodeRef,
    hover: bool,
    focus: bool,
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

    /// The bubble, drawn through the [`PortalHost`] rather than beside the mark,
    /// and then held to the edges of the window the mark stands in.
    ///
    /// Both halves are needed and they pull against each other. The portal is
    /// what makes the bubble outrank the windows: a floating window carries its
    /// own `z-index` and the dock carries another, so a bubble left where it is
    /// written is capped by its window's stacking context and painted under
    /// whatever window is in front. Overflow is not the reason and never was --
    /// the bubble is `position: fixed`, so no ancestor clips it either way.
    /// Reaching the body, though, it is bounded by nothing, and a desk docks its
    /// windows edge to edge; see `popover::place_in_window` for what that costs
    /// and what the bound buys back.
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
        let (errors, _) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        let (portal, _) = link_ctx::<Self, PortalHost>(ctx.link(), Callback::noop());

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

        if let Err(e) = popover::place_in_window(&anchor, &bubble) {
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
                aria-label={text.clone()}
                onmouseenter={link.callback(|_: MouseEvent| Msg::Hover(true))}
                onmouseleave={link.callback(|_: MouseEvent| Msg::Hover(false))}
                onfocus={link.callback(|_: FocusEvent| Msg::Focus(true))}
                onblur={link.callback(|_: FocusEvent| Msg::Focus(false))}
            >
                <icon name={kind.icon()} />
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
