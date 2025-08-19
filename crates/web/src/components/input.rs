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
    pub(crate) onremove: Option<Callback<()>>,
    #[prop_or_default]
    pub(crate) index: Option<usize>,
    #[prop_or_default]
    pub(crate) onreorder: Option<Callback<i32>>,
}

#[function_component(EditPort)]
pub(crate) fn edit_port(props: &EditPortProps) -> Html {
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
    let remove = props.onremove.as_ref().map(|c| c.reform(|_| ())).map(|onconfirm| {
        html!(<ConfirmableButton class="btn-sm btn-danger" {onconfirm}>{"Remove"}</ConfirmableButton>)
    });

    let value = value.borrow();

    html!(
        <section class="rows gap-xs">
            <section class="columns gap-xs">
            <section class="inline-form fill">
                <input class="input input-sm fill" type="text" value={value.name.clone()} {oninput} {onkeydown} />
                {remove}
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

#[function_component(ReorderPort)]
pub(crate) fn edit_port(props: &ReorderPortProps) -> Html {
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
pub(crate) struct ConfirmButtonProps {
    pub(crate) onconfirm: Callback<()>,
    pub(crate) oncancel: Callback<()>,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component(ConfirmButton)]
pub(crate) fn confirm_button(props: &ConfirmButtonProps) -> Html {
    let mut class = props.class.clone();
    class.push("btn");

    let mut danger = class.clone();
    danger.push("btn-danger");

    let mut primary = class.clone();
    primary.push("btn-primary");

    html! {
        <>
        <div class={danger} onclick={props.onconfirm.reform(|_| ())}>{"✔"}</div>
        <div class={primary} onclick={props.oncancel.reform(|_| ())}>{"✖"}</div>
        </>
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

#[function_component(ConfirmableButton)]
pub(crate) fn confirm_button(props: &ConfirmableButtonProps) -> Html {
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

        html!(<ConfirmButton class={props.class.clone()} {onconfirm} {oncancel} />)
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
pub enum Category<'a> {
    Channel(Channel),
    Aux,
    Sub(&'a str, &'a [Category<'a>]),
}

pub const FRONT: &[Category<'static>] = &[
    Category::Channel(Channel::FrontLeft),
    Category::Channel(Channel::FrontRight),
    Category::Channel(Channel::FrontCenter),
    Category::Channel(Channel::FrontLeftCenter),
    Category::Channel(Channel::FrontRightCenter),
    Category::Channel(Channel::FrontLeftWide),
    Category::Channel(Channel::FrontRightWide),
    Category::Channel(Channel::FrontLeftHigh),
    Category::Channel(Channel::FrontCenterHigh),
    Category::Channel(Channel::FrontRightHigh),
];

pub const SIDE: &[Category<'static>] = &[
    Category::Channel(Channel::SideLeft),
    Category::Channel(Channel::SideRight),
];

pub const REAR: &[Category<'_>] = &[
    Category::Channel(Channel::RearLeft),
    Category::Channel(Channel::RearRight),
    Category::Channel(Channel::RearLeftCenter),
    Category::Channel(Channel::RearRightCenter),
];

pub const TOP: &[Category<'_>] = &[
    Category::Channel(Channel::TopCenter),
    Category::Channel(Channel::TopFrontLeft),
    Category::Channel(Channel::TopFrontCenter),
    Category::Channel(Channel::TopFrontRight),
    Category::Channel(Channel::TopRightLeft),
    Category::Channel(Channel::TopRightightCenter),
    Category::Channel(Channel::TopRightRight),
    Category::Channel(Channel::TopFrontLeftCenter),
    Category::Channel(Channel::TopFrontRightCenter),
    Category::Channel(Channel::TopSideLeft),
    Category::Channel(Channel::TopSideRight),
];

pub const BOTTOM: &[Category<'_>] = &[
    Category::Channel(Channel::BottomCenter),
    Category::Channel(Channel::BottomLeftCenter),
    Category::Channel(Channel::BottomRightCenter),
];

pub const OTHER: &[Category<'static>] = &[
    Category::Sub("Front", FRONT),
    Category::Sub("Side", SIDE),
    Category::Sub("Rear", REAR),
    Category::Sub("Top", TOP),
    Category::Sub("Bottom", BOTTOM),
];

pub const BASE: &[Category<'static>] = &[
    Category::Channel(Channel::Unknown),
    Category::Channel(Channel::Silent),
    Category::Channel(Channel::Mono),
    Category::Channel(Channel::FrontLeft),
    Category::Channel(Channel::FrontRight),
    Category::Aux,
    Category::Sub("Other", OTHER),
];

#[function_component(ChannelSelect)]
pub(crate) fn channel_select(props: &ChannelSelectProps) -> Html {
    let parents = use_mut_ref(|| Vec::new());
    let this = use_mut_ref(|| BASE);

    let current = &**this.borrow();

    let mut html = VList::new();

    if let Some(back) = parents.borrow().last().copied() {
        let mut class = props.class.clone();
        class.push("btn-primary");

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
    }

    for category in current {
        match *category {
            Category::Channel(channel) => {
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
            Category::Aux => {
                let class = classes!(
                    "btn",
                    "btn-xs",
                    (matches!(props.value, Channel::Aux(..))).then_some("active")
                );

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
                        <input class="input input-xs" type="text" {oninput} {value} />
                    </>
                });
            }
            Category::Sub(title, category) => {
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
