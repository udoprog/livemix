use web_sys::HtmlElement;
use yew::prelude::*;

/// What a hand on a seam has to say.
///
/// One callback carrying three answers rather than three callbacks: they are one
/// gesture, and an owner that wired up the move and forgot the release would
/// have a division that follows the pointer and is never written down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Seamed {
    /// Moved to this fraction of the box, and still being held. **Live and
    /// unwritten**: a drag reports this on every pointer event, which is the
    /// rate a drawing follows a hand at and emphatically not the rate anything
    /// should be stored at.
    Moving(f64),
    /// Let go where it stands, which is where it is worth remembering.
    Settled,
    /// Put back to an even division. Every editor with a rail answers a
    /// double-click on the divider this way, and it is the one way back from a
    /// seam dragged nearly shut — past a handle that is by then a few pixels
    /// from the end.
    Even,
}

/// The boundary between two things stacked in one box, dragged to divide it.
///
/// **It lays itself over the boundary rather than beside it**, so grabbing it is
/// grabbing the space between the two rather than a strip of one of them, and
/// nothing it does changes what either of them is given. Where the seam *is* is
/// the owner's (`at`); this reports where a hand has put it and holds nothing.
///
/// It divides **the element it is placed in**, which has to be positioned — the
/// fraction is measured against that box, so a drag of half its height moves the
/// division half way whatever else is on the screen.
///
/// The workspace's own seams (`.window-dock-seam`, `.window-stack-seam`) are
/// drawn the same way and are deliberately not this: those are driven by the
/// window manager's drag state machine, which owns a viewport-wide catcher and
/// a drop, where this owns a pointer and nothing else.
#[derive(Properties, PartialEq)]
pub(crate) struct SeamProps {
    /// Where the seam stands, as a fraction of the box it divides.
    pub(crate) at: f64,
    /// How near the ends it may be put. A division that can be dragged shut is
    /// one that can hide a thing somebody would then have to know is there.
    #[prop_or(0.1)]
    pub(crate) min: f64,
    #[prop_or(0.9)]
    pub(crate) max: f64,
    /// What a hand on it does.
    pub(crate) onseam: Callback<Seamed>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
}

pub(crate) enum Msg {
    /// The pointer that has hold of it. From here it belongs to this seam
    /// wherever it goes, which is what lets a drag run off the end of the box
    /// it is dividing and keep dividing it.
    Grab(i32),
    Move(i32, f64),
    Release,
}

#[derive(Default)]
pub(crate) struct Seam {
    node: NodeRef,
    /// The pointer holding it, if any. Compared on every move: a second pointer
    /// crossing a seam that is already being dragged is not part of that drag.
    holding: Option<i32>,
}

impl Component for Seam {
    type Message = Msg;
    type Properties = SeamProps;

    fn create(_: &Context<Self>) -> Self {
        Self::default()
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Grab(pointer) => {
                self.holding = Some(pointer);
                true
            }
            Msg::Move(pointer, at) => {
                if self.holding != Some(pointer) {
                    return false;
                }

                let props = ctx.props();
                props
                    .onseam
                    .emit(Seamed::Moving(at.clamp(props.min, props.max)));

                // Nothing here moved: where the seam is drawn is `at`, which
                // comes back as a prop from whoever was just told.
                false
            }
            Msg::Release => {
                if self.holding.take().is_none() {
                    return false;
                }

                ctx.props().onseam.emit(Seamed::Settled);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();
        let node = self.node.clone();

        let onpointerdown = {
            let node = node.clone();

            link.batch_callback(move |e: PointerEvent| {
                // Left the way to a right-click, exactly as a fader does: a
                // menu belonging to whatever this is laid over is not this
                // control's to swallow.
                if e.button() != 0 {
                    return None;
                }

                // Whatever the press turns out to mean, it is not a text
                // selection and it is not the start of a drag belonging to
                // anything this stands in.
                e.prevent_default();
                e.stop_propagation();

                let element = node.cast::<HtmlElement>()?;
                _ = element.set_pointer_capture(e.pointer_id());

                Some(Msg::Grab(e.pointer_id()))
            })
        };

        let onpointermove = {
            let node = node.clone();

            link.batch_callback(move |e: PointerEvent| {
                // A pointer merely passing over is not a drag, and answering it
                // would cost a measurement per mouse move.
                if e.buttons() == 0 {
                    return None;
                }

                Some(Msg::Move(e.pointer_id(), fraction(&node, &e)?))
            })
        };

        let onpointerup = link.callback(|_: PointerEvent| Msg::Release);

        let onbdlclick = {
            let onseam = props.onseam.clone();

            Callback::from(move |e: MouseEvent| {
                e.stop_propagation();
                onseam.emit(Seamed::Even);
            })
        };

        html! {
            <div
                ref={self.node.clone()}
                class={classes!("seam", self.holding.is_some().then_some("seam-active"))}
                style={format!("top: {}%", props.at * 100.0)}
                title={props.title.clone()}
                {onpointerdown}
                {onpointermove}
                {onpointerup}
                onpointercancel={link.callback(|_: PointerEvent| Msg::Release)}
                ondblclick={onbdlclick}
            />
        }
    }
}

/// How far down the box this seam divides the pointer is, as a fraction of it.
///
/// **The box is this element's parent**, which is the whole of what a seam is
/// placed in: measuring the viewport instead would answer a different question
/// every time the panel moved, and a seam is read against the two things it
/// stands between.
fn fraction(node: &NodeRef, e: &PointerEvent) -> Option<f64> {
    let element = node.cast::<HtmlElement>()?;
    let rect = element.parent_element()?.get_bounding_client_rect();

    if rect.height() <= 0.0 {
        return None;
    }

    Some(((f64::from(e.client_y()) - rect.top()) / rect.height()).clamp(0.0, 1.0))
}
