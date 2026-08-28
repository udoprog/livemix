//! One channel of the mixer, wherever it is named.
//!
//! A *channel* here is anything the controller carries a fader or a tick for: an
//! input port, an output port, a bus, a send feeding one, a DCA. The element was
//! `<port>` and the pressable one was a `PortLink`, which named the commonest of
//! them and left the rest borrowing the word: a bus's band and a DCA's were
//! ports as far as the stylesheet was concerned.
//!
//! **A channel carries its own meter.** That is the reason this is a component
//! and not an element: a band is where a level is read, and a meter written out
//! beside the name at each call site is a meter that is only there where somebody
//! remembered it. Half of them had none (the row heads of the sidechain grids,
//! the bus a routing window is titled after, every strip's own name), and there
//! was nothing to notice, because each of those is one band drawn in one place.
//!
//! The exception is a channel with nothing to read: nothing passes through a
//! DCA, so [`SampleSource::None`] is a band with no meter. It is the *only* way
//! to have one, and it takes back the room the meter would have stood in rather
//! than leaving a gap under the name.

use api::Style;
use unicode_width::UnicodeWidthStr;
use yew::prelude::*;

use crate::components::{LineMeter, Meter, SampleSource, controllers};

/// How much room a name asks for, as the one custom property the stylesheet
/// sizes it by.
///
/// **A band cannot be told in CSS how long the name in it is.** There is no
/// selector for it and no unit that means "however many characters this is", so
/// the length has to cross from here — and once it has, the *rule* is the
/// stylesheet's: how a length becomes a size belongs beside the width it is
/// being fitted into. See `strip channel > span` in `style/_mix.scss`.
///
/// Display width rather than a count of characters, so a name written in a
/// script whose glyphs are twice as wide asks for twice the room, which is the
/// truth about the room it needs. It is still a heuristic: what a glyph actually
/// advances is the font's business and is not knowable here without measuring
/// it, which is a layout pass per strip per render.
pub(crate) fn name_length(name: &str) -> AttrValue {
    AttrValue::from(format!("--name-len: {}", name.width().max(1)))
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ChannelProps {
    /// What this band names, and so what its meter reads.
    #[prop_or_default]
    pub(crate) source: SampleSource,
    /// One channel of that source, or the whole of it. A band standing for a
    /// single channel (a column of the patchbay, a row of the routing matrix)
    /// meters that channel; a band naming a port or a bus outright meters its
    /// loudest, since one bar cannot show two.
    #[prop_or_default]
    pub(crate) channel: Option<usize>,
    /// Stood on its side, which is what a matrix column head is. It decides the
    /// meter too: the bar is ruled along the foot of the band, and turned, the
    /// foot is the right-hand edge.
    #[prop_or_default]
    pub(crate) vertical: bool,
    /// The controller this band names, where it names one.
    ///
    /// **A controller's reading is a pair rather than a level**, so it cannot come
    /// through [`ChannelProps::source`]: what it says and what it is told are
    /// two bars and two colours. Given here so that the band draws it the way
    /// it draws every other meter — turned where the band is turned, ruled
    /// along the foot where it is not — rather than by hanging one on the
    /// outside, which is how a column head came to have horizontal bars in a
    /// vertical band.
    #[prop_or_default]
    pub(crate) controller: Option<api::ControllerId>,
    /// Whether what this names carries MIDI, which decides how its meter reads
    /// a level rather than whether it has one; see `MeterProps::midi`.
    ///
    /// Asked of the caller for the reason the meter asks it: what a target
    /// carries is fixed for its life, and a band redraws every frame.
    #[prop_or_default]
    pub(crate) midi: bool,
    /// The colours the thing being named is drawn in. Taken as the `Style`
    /// rather than as the custom properties it produces, because turning one
    /// into the other is a fact about how a band is drawn.
    #[prop_or_default]
    pub(crate) style: Style,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    /// A press. What this used to be a separate component for; a band that
    /// answers one wears the same cursor every other pressable thing does.
    #[prop_or_default]
    pub(crate) onclick: Option<Callback<()>>,
    /// The strip's name band doubles as its drag handle.
    #[prop_or_default]
    pub(crate) draggable: bool,
    #[prop_or_default]
    pub(crate) ondragstart: Option<Callback<DragEvent>>,
    #[prop_or_default]
    pub(crate) ondragend: Option<Callback<DragEvent>>,
    /// What the browser tests read this band by; see [`crate::e2e`].
    #[prop_or_default]
    pub(crate) data_test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component]
pub(crate) fn Channel(props: &ChannelProps) -> Html {
    // Out of the flow in both shapes, so the name stays in the middle of the
    // band rather than being shouldered aside by a bar sitting beside it.
    // A controller first: it has a pair rather than a level, and the pair is drawn
    // by the same rule the single bar below it follows.
    let meter = match props.controller {
        Some(controller) => Some(html! {
            <controllers::ControllerMeters {controller} line={!props.vertical} />
        }),
        None => props.source.target().map(|target| {
            if props.vertical {
                html! {
                    <Meter
                        sample_source={props.source}
                        channel={props.channel}
                        midi={props.midi} />
                }
            } else {
                html! { <LineMeter {target} channel={props.channel} midi={props.midi} /> }
            }
        }),
    };

    let class = classes!(
        props.class.clone(),
        props.vertical.then_some("vertical"),
        props.onclick.is_some().then_some("clickable"),
        // What the stylesheet takes the meter's room back with. Written here
        // rather than asked of the caller, because the caller says what the band
        // *reads*, and whether that comes to a meter is this component's answer.
        meter.is_none().then_some("unmetered"),
    );

    let onclick = props
        .onclick
        .as_ref()
        .map(|onclick| onclick.reform(|_: MouseEvent| ()));

    html! {
        <channel
            {class}
            style={props.style.port_style()}
            title={props.title.clone()}
            data-test={props.data_test.clone()}
            draggable={props.draggable.then_some("true")}
            ondragstart={props.ondragstart.clone()}
            ondragend={props.ondragend.clone()}
            {onclick}
        >
            {props.children.clone()}
            {meter}
        </channel>
    }
}
