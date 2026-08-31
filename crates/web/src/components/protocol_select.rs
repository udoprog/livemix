use api::MidiProtocol;
use yew::prelude::*;

use crate::components::{Choice, Select, controllers};
use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: MidiProtocol,
    pub(crate) onchange: Callback<MidiProtocol>,
    /// What the press answers to, since the windows that carry one name it for
    /// themselves.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

/// How a controller's controls are read and its feedback written, as the one
/// button every closed choice in the application is. Every window asking it asks
/// it the same way, because it is one question about the controller itself.
#[function_component]
pub(crate) fn ProtocolSelect(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let options = MidiProtocol::ALL
        .into_iter()
        .map(|protocol| {
            Choice::new(protocol, l10n.text(controllers::protocol_key(protocol)))
                .key(protocol.short())
        })
        .collect::<Vec<_>>();

    html! {
        <Select<MidiProtocol>
            current={props.value}
            {options}
            prompt={l10n.text("config-protocol")}
            help={l10n.text("config-protocol-hint")}
            test={props.test.clone()}
            onchange={props.onchange.clone()}
        />
    }
}
