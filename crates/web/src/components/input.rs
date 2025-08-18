use api::{Channel, Direction};
use web_sys::HtmlInputElement;
use yew::{prelude::*, virtual_dom::VList};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct TextInputProps {
    pub(crate) value: String,
    pub(crate) onsave: Callback<String>,
}

#[function_component(TextInput)]
pub(crate) fn text_input(props: &TextInputProps) -> Html {
    let renaming = use_state(|| false);

    if *renaming {
        let oncancel = Callback::from({
            let renaming = renaming.clone();

            move |_| {
                renaming.set(false);
            }
        });

        let onsave = props.onsave.reform(move |value| {
            renaming.set(false);
            value
        });

        html!(
            <ConfirmableText value={props.value.clone()} {onsave} {oncancel} />
        )
    } else {
        let onclick = Callback::from({
            let renaming = renaming.clone();

            move |_| {
                renaming.set(true);
            }
        });

        html! {
            html!(<span class="link" title="Click to edit" {onclick}>{props.value.clone()}</span>)
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ConfirmableTextProps {
    value: String,
    onsave: Callback<String>,
    oncancel: Callback<()>,
}

#[function_component(ConfirmableText)]
pub(crate) fn confirmable_text(props: &ConfirmableTextProps) -> Html {
    let value = use_state(|| props.value.clone());

    let oninput = Callback::from({
        let value = value.clone();

        move |e: InputEvent| {
            let input = e.target_unchecked_into::<HtmlInputElement>();
            value.set(input.value());
        }
    });

    let onchange = props.onsave.reform({
        let value = value.clone();
        move |_| (*value).clone()
    });

    let onsave = props.onsave.reform({
        let value = value.clone();
        move |_| (*value).clone()
    });

    let oncancel = props.oncancel.reform(|_| ());

    html!(
        <section class="inline-form">
            <input type="text" value={(*value).clone()} {oninput} {onchange} />
            <span class="btn primary" onclick={onsave}>{"Save"}</span>
            <span class="btn" onclick={oncancel}>{"Cancel"}</span>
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

    let onconfirm = props.onconfirm.reform(move |_| ());
    let oncancel = props.onconfirm.reform(|_| ());

    let mut danger = class.clone();
    danger.push("danger");

    let mut primary = class.clone();
    primary.push("primary");

    html! {
        <>
        <div class={danger} onclick={onconfirm}>{"✔"}</div>
        <div class={primary} onclick={oncancel}>{"✖"}</div>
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
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct EditPortProps {
    pub(crate) onaddport: Callback<AddedPort>,
    pub(crate) direction: Direction,
    pub(crate) number: u32,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(EditPort)]
pub(crate) fn edit_port(props: &EditPortProps) -> Html {
    let state = use_state(|| None::<AddedPort>);

    if let Some(s) = &*state {
        let oninputname = Callback::from({
            let state = state.clone();

            move |e: InputEvent| {
                let input = e.target_unchecked_into::<HtmlInputElement>();

                if let Some(mut s) = (*state).clone() {
                    s.name = input.value();
                    state.set(Some(s));
                }
            }
        });

        let onchangename = Callback::from({
            let state = state.clone();

            move |e: Event| {
                let input = e.target_unchecked_into::<HtmlInputElement>();

                if let Some(mut s) = (*state).clone() {
                    s.name = input.value();
                    state.set(Some(s));
                }
            }
        });

        let onsave = props.onaddport.reform({
            let s = s.clone();
            move |_: MouseEvent| s.clone()
        });

        let oncancel = Callback::from({
            let state = state.clone();

            move |_| {
                state.set(None);
            }
        });

        let onchangechannel = Callback::from({
            let state = state.clone();
            move |channel: Channel| {
                if let Some(mut s) = (*state).clone() {
                    s.channel = channel;
                    state.set(Some(s));
                }
            }
        });

        html! {
            <section class="text-sm inline-form">
                <input type="text" value={s.name.clone()} oninput={oninputname} onchange={onchangename} />
                <ChannelSelect class="btn btn-sm" value={s.channel} onchange={onchangechannel} />
                <span class="btn primary" onclick={onsave}>{"Save"}</span>
                <span class="btn" onclick={oncancel}>{"Cancel"}</span>
            </section>
        }
    } else {
        let base = match props.direction {
            Direction::Input => "recording",
            Direction::Output => "playback",
        };

        let number = props.number;

        let onclick = Callback::from(move |_| {
            state.set(Some(AddedPort {
                name: format!("{base}_{number}"),
                channel: Channel::None,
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
