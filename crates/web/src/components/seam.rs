use web_sys::HtmlElement;
use yew::prelude::*;

/// What a hand on a seam has to say.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Seamed {
    Moving(f64),
    Settled,
    Even,
}

/// The boundary between two things stacked in one box, dragged to divide it.
#[derive(Properties, PartialEq)]
pub(crate) struct SeamProps {
    pub(crate) at: f64,
    #[prop_or(0.1)]
    pub(crate) min: f64,
    #[prop_or(0.9)]
    pub(crate) max: f64,
    pub(crate) onseam: Callback<Seamed>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
}

pub(crate) enum Msg {
    Grab(i32),
    Move(i32, f64),
    Release,
}

#[derive(Default)]
pub(crate) struct Seam {
    node: NodeRef,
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
fn fraction(node: &NodeRef, e: &PointerEvent) -> Option<f64> {
    let element = node.cast::<HtmlElement>()?;
    let rect = element.parent_element()?.get_bounding_client_rect();

    if rect.height() <= 0.0 {
        return None;
    }

    Some(((f64::from(e.client_y()) - rect.top()) / rect.height()).clamp(0.0, 1.0))
}
