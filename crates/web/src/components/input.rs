use api::{Channel, Direction};
use web_sys::HtmlInputElement;
use yew::{prelude::*, virtual_dom::VList};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct EditPortProps {
    pub(crate) name: String,
    pub(crate) direction: Direction,
    pub(crate) channel: Channel,
    pub(crate) onsave: Callback<AddedPort>,
    pub(crate) onedit: Callback<bool>,
}

#[function_component(EditPort)]
pub(crate) fn edit_port(props: &EditPortProps) -> Html {
    let editing = use_state(|| false);
    let onedit = props.onedit.clone();

    use_effect_with(*editing, move |editing| {
        onedit.emit(*editing);
    });

    if *editing {
        let oncancel = Callback::from({
            let editing = editing.setter();

            move |_| {
                editing.set(false);
            }
        });

        let onsave = props.onsave.reform(move |value| {
            editing.set(false);
            value
        });

        html!(
            <EditPortInput
                name={props.name.clone()}
                direction={props.direction}
                channel={props.channel}
                number={0}
                edited={true}
                {onsave} {oncancel} />
        )
    } else {
        let onclick = Callback::from({
            let editing = editing.setter();

            move |_| {
                editing.set(true);
            }
        });

        html! {
            html! {
                <section class="rows gap-sm">
                    <span class="link text text-sm" title="Click to edit" onclick={onclick.clone()}>{props.name.clone()}</span>
                </section>
            }
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct EditPortInputProps {
    name: String,
    direction: Direction,
    channel: Channel,
    number: u32,
    edited: bool,
    onsave: Callback<AddedPort>,
    oncancel: Callback<()>,
}

#[function_component(EditPortInput)]
pub(crate) fn edit_port_input(props: &EditPortInputProps) -> Html {
    let value = use_state(|| AddedPort {
        name: props.name.clone(),
        channel: props.channel.clone(),
        edited: props.edited,
    });

    let oninput = Callback::from({
        let value = value.clone();

        move |e: InputEvent| {
            let input = e.target_unchecked_into::<HtmlInputElement>();
            let mut v = (*value).clone();
            v.name = input.value();
            v.edited = true;
            value.set(v);
        }
    });

    let onkeydown = Callback::from({
        let value = value.clone();
        let onsave = props.onsave.clone();

        move |e: KeyboardEvent| {
            if e.key() == "enter" {
                onsave.emit((*value).clone());
            }
        }
    });

    let onsave = props.onsave.reform({
        let value = value.clone();
        move |_| (*value).clone()
    });

    let onchangechannel = Callback::from({
        let value = value.clone();
        let direction = props.direction;
        let number = props.number;

        move |channel: Channel| {
            let mut v = (*value).clone();
            v.channel = channel;

            if !v.edited {
                if channel == Channel::None {
                    v.name = format!("{}_{}", direction.port_name(), number);
                } else {
                    v.name = format!("{}_{}_{}", direction.port_name(), number, channel.short());
                }
            }

            value.set(v);
        }
    });

    let oncancel = props.oncancel.reform(|_| ());

    html!(
        <section class="rows gap-xs">
            <section class="inline-form text-sm">
                <input type="text" value={value.name.clone()} {oninput} {onkeydown} />
                <span class="btn primary btn-sm" onclick={onsave}>{"Save"}</span>
                <span class="btn btn-sm" onclick={oncancel}>{"Cancel"}</span>
            </section>
            <section class="inline-form">
                <ChannelSelect class="btn btn-xs channel" value={value.channel} onchange={onchangechannel} />
            </section>
        </section>
    )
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
    danger.push("danger");

    let mut primary = class.clone();
    primary.push("primary");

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

#[derive(Clone)]
pub(crate) struct AddedPort {
    pub(crate) name: String,
    pub(crate) channel: Channel,
    pub(crate) edited: bool,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct AddPortProps {
    pub(crate) onaddport: Callback<AddedPort>,
    pub(crate) direction: Direction,
    pub(crate) number: u32,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(AddPort)]
pub(crate) fn add_port(props: &AddPortProps) -> Html {
    let state = use_state(|| None::<AddedPort>);

    if let Some(p) = &*state {
        let onsave = props.onaddport.reform({
            let state = state.clone();
            move |value| {
                state.set(None);
                value
            }
        });

        let oncancel = Callback::from({
            let state = state.clone();
            move |_| {
                state.set(None);
            }
        });

        html! {
            <EditPortInput
                name={p.name.clone()}
                direction={props.direction}
                channel={p.channel}
                number={props.number}
                edited={p.edited}
                {onsave}
                {oncancel} />
        }
    } else {
        let base = props.direction.port_name();
        let number = props.number;

        let onclick = Callback::from(move |_| {
            state.set(Some(AddedPort {
                name: format!("{base}_{number}"),
                channel: Channel::None,
                edited: false,
            }));
        });

        html! {
            <button class="btn btn-sm primary" {onclick}>{"+port"}</button>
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

#[function_component(ChannelSelect)]
pub(crate) fn channel_select(props: &ChannelSelectProps) -> Html {
    let class = props.class.clone();

    let mut html = VList::new();

    for channel in [Channel::None, Channel::FrontLeft, Channel::FrontRight] {
        let onclick = props.onchange.reform(move |_| channel);

        html.push(html! {
            <section class={classes!(class.clone(), (props.value == channel).then_some("active"))} {onclick}>
                {channel.short()}
            </section>
        });
    }

    html.into()
}
