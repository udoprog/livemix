use api::{AuxPort, Channel, Direction};
use web_sys::HtmlInputElement;
use yew::{prelude::*, virtual_dom::VList};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct EditPortProps {
    pub(crate) name: String,
    pub(crate) direction: Direction,
    pub(crate) channel: Channel,
    pub(crate) length: usize,
    pub(crate) edited: bool,
    pub(crate) onsave: Callback<AddedPort>,
    pub(crate) oncancel: Callback<()>,
    #[prop_or_default]
    pub(crate) index: Option<usize>,
    #[prop_or_default]
    pub(crate) onreorder: Option<Callback<i32>>,
}

#[function_component]
pub(crate) fn EditPort(props: &EditPortProps) -> Html {
    let value = use_mut_ref(|| AddedPort {
        name: props.name.clone(),
        channel: props.channel.clone(),
        edited: props.edited,
    });

    let oninput = Callback::from({
        let value = value.clone();

        move |e: InputEvent| {
            let input = e.target_unchecked_into::<HtmlInputElement>();
            let mut v = value.borrow_mut();
            v.name = input.value();
            v.edited = true;
        }
    });

    let onkeydown = Callback::from({
        let value = value.clone();
        let onsave = props.onsave.clone();

        move |e: KeyboardEvent| {
            if e.key().eq_ignore_ascii_case("enter") {
                onsave.emit(value.borrow().clone());
            }
        }
    });

    let onsave = props.onsave.reform({
        let value = value.clone();
        move |_| value.borrow().clone()
    });

    let length = props.length;

    let onchangechannel = Callback::from({
        let value = value.clone();
        let direction = props.direction;

        move |channel: Channel| {
            let mut v = value.borrow_mut();
            v.channel = channel;

            if !v.edited {
                if channel == Channel::Mono {
                    v.name = format!("{}{length}", direction.port_name());
                } else {
                    v.name = format!("{}{length}_{}", direction.port_name(), channel.as_repr());
                }
            }
        }
    });

    let index = props.index;

    let onreorder = props.onreorder.clone().and_then(move |onreorder| {
        let index = index?;
        Some(html!(<ReorderPort {index} {length} {onreorder} />))
    });

    let oncancel = props.oncancel.reform(|_| ());

    let value = value.borrow();

    html!(
        <section class="rows gap-xs">
            <section class="columns gap-xs">
            <section class="inline-form fill">
                <input class="input input-sm fill" type="text" value={value.name.clone()} {oninput} {onkeydown} />
                <span class="btn btn-sm btn-primary" onclick={onsave}>{"Save"}</span>
                <span class="btn btn-sm" onclick={oncancel}>{"Cancel"}</span>
            </section>
            {onreorder}
            </section>
            <section class="inline-form">
                <ChannelSelect class="btn btn-xs channel" value={value.channel} onchange={onchangechannel} />
            </section>
        </section>
    )
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ReorderPortProps {
    pub(crate) index: usize,
    pub(crate) length: usize,
    #[prop_or_default]
    pub(crate) onreorder: Callback<i32>,
}

#[function_component]
pub(crate) fn ReorderPort(props: &ReorderPortProps) -> Html {
    let onreorder = |number: i32| props.onreorder.reform(move |_| number);

    let up = {
        let class = classes!(
            "btn",
            "btn-sm",
            "btn-symbol",
            (props.index == 0).then_some("disabled")
        );
        let onclick = onreorder(-1);
        html!(<span {class} {onclick}>{"🠉"}</span>)
    };

    let down = {
        let class = classes!(
            "btn",
            "btn-sm",
            "btn-symbol",
            (props.index.saturating_add(1) >= props.length).then_some("disabled")
        );
        let onclick = onreorder(1);
        html!(<span {class} {onclick}>{"🠋"}</span>)
    };

    html! {
        <section class="inline-form">
            {up}
            {down}
        </section>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ConfirmableButtonProps {
    pub(crate) onconfirm: Callback<()>,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component]
pub(crate) fn ConfirmableButton(props: &ConfirmableButtonProps) -> Html {
    let confirm = use_state(|| false);

    if *confirm {
        let onconfirm = props.onconfirm.reform({
            let confirm = confirm.clone();

            move |_| {
                confirm.set(false);
                ()
            }
        });

        let oncancel = Callback::from(move |_| {
            confirm.set(false);
        });

        let class = classes!(props.class.clone(), "btn");
        let ask = classes!(class.clone(), "btn-input", "disabled");
        let danger = classes!(class.clone(), "btn-danger");
        let primary = classes!(class.clone(), "btn-primary");

        html! {
            <>
            <div class={ask}>{props.children.clone()}{"?"}</div>
            <div class={danger} onclick={onconfirm} title="Confirm">{"✔"}</div>
            <div class={primary} onclick={oncancel} title="Cancel">{"🗙"}</div>
            </>
        }
    } else {
        let onclick = Callback::from(move |_| {
            confirm.set(true);
        });

        let mut class = props.class.clone();
        class.push("btn");

        html! {
            <div class={class} {onclick}>{props.children.clone()}</div>
        }
    }
}

#[derive(PartialEq, Eq, Debug, Clone)]
pub(crate) struct AddedPort {
    pub(crate) name: String,
    pub(crate) channel: Channel,
    pub(crate) edited: bool,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct AddPortProps {
    pub(crate) onaddport: Callback<AddedPort>,
    pub(crate) direction: Direction,
    pub(crate) length: usize,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(AddPort)]
pub(crate) fn add_port(props: &AddPortProps) -> Html {
    let state = use_state(|| false);

    if *state {
        let onsave = props.onaddport.reform({
            let state = state.clone();
            move |value| {
                state.set(false);
                value
            }
        });

        let oncancel = Callback::from({
            let state = state.clone();
            move |_| {
                state.set(false);
            }
        });

        let base = props.direction.port_name();
        let length = props.length;

        html! {
            <EditPort
                name={format!("{base}_{length}")}
                direction={props.direction}
                channel={Channel::Mono}
                edited={false}
                {length}
                {onsave}
                {oncancel} />
        }
    } else {
        let onclick = Callback::from(move |_| {
            state.set(true);
        });

        html! {
            <button class="btn btn-sm btn-primary" {onclick}>{"+port"}</button>
        }
    }
}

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
    Element::Category("Front", FRONT),
    Element::Category("Side", SIDE),
    Element::Category("Rear", REAR),
    Element::Category("Top", TOP),
    Element::Category("Bottom", BOTTOM),
    Element::Category("LFE", LFE),
    Element::Aux,
];

pub const BASE: &[Element<'static>] = &[
    Element::Channel(Channel::Unknown),
    Element::Channel(Channel::Silent),
    Element::Channel(Channel::Mono),
    Element::Channel(Channel::FrontLeft),
    Element::Channel(Channel::FrontRight),
    Element::Category("Other", OTHER),
];

#[function_component(ChannelSelect)]
pub(crate) fn channel_select(props: &ChannelSelectProps) -> Html {
    let parents = use_mut_ref(|| Vec::new());
    let this = use_mut_ref(|| BASE);

    let current = &**this.borrow();

    let mut html = VList::new();

    if let Some(back) = parents.borrow().last().copied() {
        let mut class = props.class.clone();
        class.push("btn-warning");

        let onclick = Callback::from({
            let this = this.clone();
            let parents = parents.clone();

            move |_| {
                *this.borrow_mut() = back;
                parents.borrow_mut().pop();
            }
        });

        html.push(html! {
            <section {class} {onclick}>{"Back"}</section>
        });
    } else {
        if !current
            .iter()
            .any(|e| matches!(*e, Element::Channel(c) if c == props.value))
        {
            let mut class = props.class.clone();
            class.push("btn-primary");
            class.push("active");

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
                    <section class={classes!(class.clone(), (props.value == channel).then_some("active"))} {onclick} {title}>
                        {channel.as_repr()}
                    </section>
                });
            }
            Element::Aux => {
                let class = classes!(
                    "btn",
                    "btn-xs",
                    (matches!(props.value, Channel::Aux(..))).then_some("active"),
                    "disabled",
                );

                let onkeydown = Callback::from({
                    let this = this.clone();
                    let parents = parents.clone();

                    move |e: KeyboardEvent| {
                        if e.key().eq_ignore_ascii_case("enter") {
                            *this.borrow_mut() = BASE;
                            parents.borrow_mut().clear();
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
                        <section {class}>{"Aux:"}</section>
                        <input class="input input-xs input-narrow" type="text" {onkeydown} {oninput} {value} />
                    </>
                });
            }
            Element::Category(title, category) => {
                let mut class = props.class.clone();
                class.push("btn-primary");

                let onclick = Callback::from({
                    let this = this.clone();
                    let parents = parents.clone();

                    move |_| {
                        *this.borrow_mut() = category;
                        parents.borrow_mut().push(current);
                    }
                });

                html.push(html! {
                    <section {class} {onclick}>{title}</section>
                });
            }
        }
    }

    html.into()
}
