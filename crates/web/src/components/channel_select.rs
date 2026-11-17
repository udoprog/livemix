//! The channel picker: a drill-down over the channel positions a mono port can
//! be mapped to.

use api::{AuxPort, Channel};
use web_sys::HtmlInputElement;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::press;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ChannelSelectProps {
    pub(crate) onchange: Callback<Channel>,
    pub(crate) value: Channel,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[derive(Debug, Clone, Copy)]
pub enum Element<'a> {
    Channel(Channel),
    Aux,
    Category(&'a str, &'a [Element<'a>]),
}

pub const FRONT: &[Element<'static>] = &[
    Element::Channel(Channel::FrontLeft),
    Element::Channel(Channel::FrontRight),
    Element::Channel(Channel::FrontCenter),
    Element::Channel(Channel::FrontLeftCenter),
    Element::Channel(Channel::FrontRightCenter),
    Element::Channel(Channel::FrontLeftWide),
    Element::Channel(Channel::FrontRightWide),
    Element::Channel(Channel::FrontLeftHigh),
    Element::Channel(Channel::FrontCenterHigh),
    Element::Channel(Channel::FrontRightHigh),
];

pub const SIDE: &[Element<'static>] = &[
    Element::Channel(Channel::SideLeft),
    Element::Channel(Channel::SideRight),
];

pub const REAR: &[Element<'_>] = &[
    Element::Channel(Channel::RearLeft),
    Element::Channel(Channel::RearRight),
    Element::Channel(Channel::RearLeftCenter),
    Element::Channel(Channel::RearRightCenter),
];

pub const TOP: &[Element<'_>] = &[
    Element::Channel(Channel::TopCenter),
    Element::Channel(Channel::TopFrontLeft),
    Element::Channel(Channel::TopFrontCenter),
    Element::Channel(Channel::TopFrontRight),
    Element::Channel(Channel::TopRightLeft),
    Element::Channel(Channel::TopRightightCenter),
    Element::Channel(Channel::TopRightRight),
    Element::Channel(Channel::TopFrontLeftCenter),
    Element::Channel(Channel::TopFrontRightCenter),
    Element::Channel(Channel::TopSideLeft),
    Element::Channel(Channel::TopSideRight),
];

pub const BOTTOM: &[Element<'_>] = &[
    Element::Channel(Channel::BottomCenter),
    Element::Channel(Channel::BottomLeftCenter),
    Element::Channel(Channel::BottomRightCenter),
];

pub const LFE: &[Element<'_>] = &[
    Element::Channel(Channel::LFE),
    Element::Channel(Channel::LFE2),
    Element::Channel(Channel::LeftLFE),
    Element::Channel(Channel::RightLFE),
];

pub const OTHER: &[Element<'static>] = &[
    Element::Category("channel-cat-front", FRONT),
    Element::Category("channel-cat-side", SIDE),
    Element::Category("channel-cat-rear", REAR),
    Element::Category("channel-cat-top", TOP),
    Element::Category("channel-cat-bottom", BOTTOM),
    Element::Category("channel-cat-lfe", LFE),
    Element::Aux,
];

pub const BASE: &[Element<'static>] = &[
    Element::Channel(Channel::Unknown),
    Element::Channel(Channel::Silent),
    Element::Channel(Channel::Mono),
    Element::Channel(Channel::FrontLeft),
    Element::Channel(Channel::FrontRight),
    Element::Category("channel-cat-other", OTHER),
];

#[function_component]
pub(crate) fn ChannelSelect(props: &ChannelSelectProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let parents = use_mut_ref(Vec::new);
    let this = use_mut_ref(|| BASE);
    let redraw = use_force_update();

    let current = &**this.borrow();

    let mut html = VList::new();

    if let Some(back) = parents.borrow().last().copied() {
        let class = props.class.clone();

        let onclick = Callback::from({
            let this = this.clone();
            let parents = parents.clone();
            let redraw = redraw.clone();

            move |_| {
                *this.borrow_mut() = back;
                parents.borrow_mut().pop();
                redraw.force_update();
            }
        });

        html.push(html! {
            <section {class} role="button" tabindex="0" data-test="channel-back" {onclick} onkeydown={press()}>{l10n.text("channel-back")}</section>
        });
    } else {
        if !current
            .iter()
            .any(|e| matches!(*e, Element::Channel(c) if c == props.value))
        {
            let mut class = props.class.clone();
            class.push(plinth::class::PRIMARY);
            class.push(class::ACTIVE);

            html.push(html! {
                <section {class}>{props.value.as_repr()}</section>
            });
        }
    }

    for category in current {
        match *category {
            Element::Channel(channel) => {
                let class = props.class.clone();

                let onclick = props.onchange.reform({
                    let this = this.clone();
                    let parents = parents.clone();

                    move |_| {
                        *this.borrow_mut() = BASE;
                        parents.borrow_mut().clear();
                        channel
                    }
                });

                let title = channel.title();

                html.push(html! {
                    <section
                        class={classes!(class.clone(), (props.value == channel).then_some(class::ACTIVE))}
                        role="button"
                        tabindex="0"
                        {onclick}
                        onkeydown={press()}
                        {title}
                    >
                        {channel.as_repr()}
                    </section>
                });
            }
            Element::Aux => {
                let class = classes!(
                    plinth::class::BUTTON,
                    (matches!(props.value, Channel::Aux(..))).then_some(class::ACTIVE),
                    class::DISABLED,
                );

                let onkeydown = Callback::from({
                    let this = this.clone();
                    let parents = parents.clone();
                    let redraw = redraw.clone();

                    move |e: KeyboardEvent| {
                        if e.key().eq_ignore_ascii_case("enter") {
                            *this.borrow_mut() = BASE;
                            parents.borrow_mut().clear();
                            redraw.force_update();
                        }
                    }
                });

                let oninput = props.onchange.reform(move |e: InputEvent| {
                    let input: HtmlInputElement = e.target_unchecked_into();

                    match input.value().parse::<AuxPort>() {
                        Ok(value) => Channel::Aux(value),
                        Err(..) => Channel::Unknown,
                    }
                });

                let value = match props.value {
                    Channel::Aux(value) => value.to_string(),
                    _ => String::new(),
                };

                html.push(html! {
                    <>
                        <section {class}>{l10n.text("channel-aux")}</section>
                        <input class={classes!(class::INPUT_TEXT, class::INPUT_NARROW)} type="text" {onkeydown} {oninput} {value} />
                    </>
                });
            }
            Element::Category(title, category) => {
                let mut class = props.class.clone();
                class.push(plinth::class::PRIMARY);

                let onclick = Callback::from({
                    let this = this.clone();
                    let parents = parents.clone();
                    let redraw = redraw.clone();

                    move |_| {
                        *this.borrow_mut() = category;
                        parents.borrow_mut().push(current);
                        redraw.force_update();
                    }
                });

                html.push(html! {
                    <section {class} role="button" tabindex="0" {onclick} onkeydown={press()}>{l10n.text(title)}</section>
                });
            }
        }
    }

    html.into()
}
