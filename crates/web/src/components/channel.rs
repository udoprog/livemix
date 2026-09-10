//! One channel of the mixer, wherever it is named.

use api::Style;
use unicode_width::UnicodeWidthStr;
use yew::prelude::*;

use crate::components::{LineMeter, Meter, SampleSource, controllers};
use crate::ui::press;

/// How much room a name asks for, as the one custom property the stylesheet
/// sizes it by.
pub(crate) fn name_length(name: &str) -> AttrValue {
    AttrValue::from(format!("--name-len: {}", name.width().max(1)))
}

/// Which side of a stereo pair a channel is, in the short form a label or a
/// column head has room for. A channel with no pair to be a side of is M, and
/// that is the only answer it gets anywhere.
pub(crate) fn channel_side(channel: usize, width: usize) -> &'static str {
    match width {
        0..=1 => "M",
        _ if channel == 0 => "L",
        _ => "R",
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ChannelProps {
    #[prop_or_default]
    pub(crate) source: SampleSource,
    #[prop_or_default]
    pub(crate) channel: Option<usize>,
    #[prop_or_default]
    pub(crate) vertical: bool,
    #[prop_or_default]
    pub(crate) controller: Option<api::ControllerId>,
    #[prop_or_default]
    pub(crate) midi: bool,
    #[prop_or_default]
    pub(crate) style: Style,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) onclick: Option<Callback<()>>,
    #[prop_or_default]
    pub(crate) ondblclick: Option<Callback<MouseEvent>>,
    #[prop_or_default]
    pub(crate) oncontextmenu: Option<Callback<MouseEvent>>,
    #[prop_or_default]
    pub(crate) node_ref: NodeRef,
    #[prop_or_default]
    pub(crate) draggable: bool,
    #[prop_or_default]
    pub(crate) ondragstart: Option<Callback<DragEvent>>,
    #[prop_or_default]
    pub(crate) ondragend: Option<Callback<DragEvent>>,
    #[prop_or_default]
    pub(crate) data_test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component]
pub(crate) fn Channel(props: &ChannelProps) -> Html {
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
                html! { <LineMeter target={Some(target)} channel={props.channel} midi={props.midi} /> }
            }
        }),
    };

    let pressable = props.onclick.is_some();

    let class = classes!(
        props.class.clone(),
        props.vertical.then_some("vertical"),
        pressable.then_some("clickable"),
    );

    let onclick = props
        .onclick
        .as_ref()
        .map(|onclick| onclick.reform(|_: MouseEvent| ()));

    html! {
        <channel
            ref={props.node_ref.clone()}
            {class}
            style={props.style.port_style()}
            title={props.title.clone()}
            data-test={props.data_test.clone()}
            draggable={props.draggable.then_some("true")}
            ondragstart={props.ondragstart.clone()}
            ondragend={props.ondragend.clone()}
            oncontextmenu={props.oncontextmenu.clone()}
            ondblclick={props.ondblclick.clone()}
            role={pressable.then_some("button")}
            tabindex={pressable.then_some("0")}
            onkeydown={pressable.then(press)}
            {onclick}
        >
            {props.children.clone()}
            {meter}
        </channel>
    }
}
