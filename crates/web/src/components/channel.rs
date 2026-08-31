//! One channel of the mixer, wherever it is named.

use api::Style;
use unicode_width::UnicodeWidthStr;
use yew::prelude::*;

use crate::components::{LineMeter, Meter, SampleSource, controllers};

/// How much room a name asks for, as the one custom property the stylesheet
/// sizes it by.
pub(crate) fn name_length(name: &str) -> AttrValue {
    AttrValue::from(format!("--name-len: {}", name.width().max(1)))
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
                html! { <LineMeter target={Some(target)} channel={props.channel} midi={props.midi} /> }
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
