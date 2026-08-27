use api::MidiMeter;
use yew::prelude::*;

use crate::components::{Choice, Select};
use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The setting currently selected.
    pub(crate) value: MidiMeter,
    pub(crate) onchange: Callback<MidiMeter>,
}

/// Whether a strip draws a MIDI meter beside its audio one, as the one button
/// every closed choice in the application is.
///
/// **A `Select` rather than a `Switch`, because there are three answers and one
/// of them is a deferral.** `Auto` is not "off": it is the strip declining to be
/// told, and reading the channel's own signal instead. A two-state switch would
/// have to pick one of the other two to stand for it, and whichever it picked
/// would be a lie on half the desk.
///
/// Each answer carries its own hint, since what separates them is not what they
/// *are* but what each does to a channel that already carries the other thing;
/// see [`MidiMeter`], which is where that rule lives.
#[function_component]
pub(crate) fn MidiSelect(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let options = vec![
        Choice::new(MidiMeter::Auto, l10n.text("config-midi-auto"))
            .key("auto")
            .hint(l10n.text("config-midi-auto-hint")),
        Choice::new(MidiMeter::On, l10n.text("config-midi-on"))
            .key("on")
            .hint(l10n.text("config-midi-on-hint")),
        Choice::new(MidiMeter::Off, l10n.text("config-midi-off"))
            .key("off")
            .hint(l10n.text("config-midi-off-hint")),
    ];

    html! {
        <Select<MidiMeter>
            current={props.value}
            {options}
            prompt={l10n.text("config-midi")}
            help={l10n.text("config-midi-hint")}
            test="config-midi"
            onchange={props.onchange.clone()}
        />
    }
}
