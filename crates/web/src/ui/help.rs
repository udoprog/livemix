//! The marks that sit beside a label and say something on hover: what a setting
//! does, why a value will not be accepted, and why one cannot be saved.

use web_sys::HtmlElement;
use yew::prelude::*;

use crate::class;
use crate::ctx::link_ctx;
use crate::error::ErrorSink;
use crate::ui::ticker::Ticker;
use crate::ui::{PortalHost, popover};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) text: AttrValue,
}

/// A [`Help`] mark that also leads to the manual: the `id` of the page that
/// says more.
#[derive(Properties, PartialEq)]
pub(crate) struct ManualProps {
    pub(crate) text: AttrValue,
    pub(crate) page: AttrValue,
}

/// **How anything opens the manual at one of its pages**, given by the app.
/// A bubble is a hover away and cannot hold a link, so the mark itself is what
/// is pressed.
#[derive(Clone, PartialEq)]
pub(crate) struct Manual {
    pub(crate) open: Callback<AttrValue>,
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
            Kind::Help => class::FORM_HELP,
            Kind::Mistake => class::FORM_MISTAKE,
            Kind::Conflict => class::FORM_CONFLICT,
        }
    }

    fn bubble(self) -> &'static str {
        match self {
            Kind::Help => class::FORM_HELP_BUBBLE,
            Kind::Mistake => class::FORM_MISTAKE_BUBBLE,
            Kind::Conflict => class::FORM_CONFLICT_BUBBLE,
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
    #[prop_or_default]
    onpress: Option<Callback<()>>,
}

pub(crate) enum Msg {
    Hover(bool),
    Focus(bool),
    Settle,
}

/// How often an open bubble asks whether the desk moved under it. A window
/// re-flows in one step rather than gliding, so this only has to be short
/// enough that the bubble is never *seen* behind -- but a browser window being
/// dragged wider re-flows continuously, which is the case that wants a frame
/// rather than a tenth of a second.
const SETTLE_MS: i32 = 16;

struct Mark {
    anchor: NodeRef,
    bubble: NodeRef,
    hover: bool,
    focus: bool,
    placed: Option<popover::Placement>,
    /// Runs only while the bubble is up: see [`Mark::settle`]. Dropping it
    /// stops the clock, so closing the bubble and dropping the mark both do.
    follow: Option<Ticker>,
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
                class={classes!(class::FORM_HELP_BUBBLE, kind.bubble())}
                ref={self.bubble.clone()}
            >
                {text.clone()}
            </span>
        };

        self.portal.draw(bubble)
    }

    /// **Put the bubble where it belongs, if that is not where it already is.**
    ///
    /// The bubble is open only while the mark is hovered or focused, and the
    /// desk moves underneath it for reasons the reader had nothing to do with:
    /// the browser window is resized, a window opens or closes and the dock
    /// re-flows edge to edge, something above the mark in the page wraps. None
    /// of those is the reader letting go, so the bubble follows rather than
    /// closing -- and following means asking, because a moved anchor raises no
    /// event of its own and re-rendering this mark is not what moved it.
    ///
    /// Asking is cheap and writing is not, so the placement is only written
    /// when one of the things it is decided from has changed. See
    /// [`popover::Placement`] for what those are.
    fn settle(&mut self) {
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

        // Unreadable rather than unchanged: there is nothing to compute a place
        // from, and placing would fail for the same reason. Saying so once a
        // frame for as long as a bubble is up would be worse than waiting for
        // the next tick to be able to answer.
        let Some(placement) = popover::placement_in_window(&anchor, &bubble) else {
            return;
        };

        if self.placed == Some(placement) {
            return;
        }

        self.placed = Some(placement);

        if let Err(e) = popover::place_in_window(&anchor, &bubble) {
            self.errors.emit(e);
        }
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
            follow: None,
            errors,
            portal,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        let was = self.open();

        match msg {
            Msg::Hover(hover) => self.hover = hover,
            Msg::Focus(focus) => self.focus = focus,
            // Nothing to draw: the placement is written straight onto the
            // bubble that is already standing.
            Msg::Settle => {
                self.settle();
                return false;
            }
        }

        was != self.open()
    }

    /// The first placement is made here rather than waited for, because the
    /// bubble is revealed only once it has one -- see `popover::place_within`
    /// on the flash in the corner that costs. The clock is only for the moves
    /// that come after.
    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.settle();

        match (self.open(), self.follow.is_some()) {
            (true, false) => {
                self.follow = Some(Ticker::every(ctx, SETTLE_MS, || Msg::Settle));
            }
            (false, true) => self.follow = None,
            _ => (),
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let MarkProps {
            text,
            kind,
            onpress,
        } = ctx.props();
        let kind = *kind;

        let onclick = onpress.clone().map(|onpress| {
            Callback::from(move |e: MouseEvent| {
                e.stop_propagation();
                onpress.emit(());
            })
        });

        let onkeydown = onpress.clone().map(|onpress| {
            Callback::from(move |e: KeyboardEvent| {
                if e.key() == "Enter" || e.key() == " " {
                    e.prevent_default();
                    onpress.emit(());
                }
            })
        });

        let role = if onpress.is_some() {
            "button"
        } else {
            kind.role()
        };

        html! {
            <span
                class={classes!(kind.class(), onpress.is_some().then_some(class::FORM_HELP_MANUAL))}
                ref={self.anchor.clone()}
                tabindex="0"
                {role}
                aria-label={text.clone()}
                {onclick}
                {onkeydown}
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

/// A [`Help`] mark that opens the manual at the page that says more when it is
/// pressed, and says so in its bubble.
#[function_component]
pub(crate) fn ManualHelp(props: &ManualProps) -> Html {
    let l10n = use_context::<crate::l10n::Phrases>();
    let manual = use_context::<Manual>();

    let more = l10n.map(|l10n| l10n.text("help-read-more"));
    let text = match more {
        Some(more) => AttrValue::from(format!("{} {more}", props.text)),
        None => props.text.clone(),
    };

    let onpress = manual.map(|manual| {
        let page = props.page.clone();
        manual.open.reform(move |()| page.clone())
    });

    html! { <Mark kind={Kind::Help} {text} {onpress} /> }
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
