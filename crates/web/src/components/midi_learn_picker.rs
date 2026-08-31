//! Which controller was meant, when two of them moved at once.
//!
//! Learning binds whatever a controller sends next, and until now it bound the
//! *first* thing that arrived and stopped listening. Two hands on two surfaces
//! is then a coin toss nobody is shown: the one you meant loses about half the
//! time, and nothing on screen says a choice was made at all.
//!
//! The desk collects instead. Everything inside a short window is a candidate,
//! and what happens next depends on how many there are -- one binds without
//! asking, because the ordinary gesture must not gain a press, and several are
//! held for this to ask about. See `SharedState::close_midi_learn_window`.
//!
//! # It is drawn where the desk is, not where the hand was
//!
//! There is no pointer to hang this off: the question is asked by a *message
//! arriving*, which happens wherever the person's hands are and not wherever
//! their pointer was left. So it hangs off the toolbar's MIDI entry, which is
//! the one place on screen that is always about this.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{controllers, midi_mappings};
use crate::l10n::L10n;
use crate::state::Listener;
use crate::ui::ContextMenu;

pub(crate) enum Msg {
    Changed,
    Pick(Option<api::MidiLearnCandidate>),
    SetGlobal(Global),
    SetL10n(L10n),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What the menu hangs off, which is the toolbar's own MIDI entry.
    pub(crate) anchor: NodeRef,
}

pub(crate) struct MidiLearnPicker {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _learn: Listener<()>,
}

impl Component for MidiLearnPicker {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(Msg::SetGlobal))
            .expect("missing global");

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(Msg::SetL10n))
            .expect("missing l10n");

        let _learn = global.on_midi_learn(link.callback(|()| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _learn,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            // **A dismissal is an answer too.** `None` binds nothing and stops
            // the desk waiting, because leaving it armed would bind the next
            // stray message to whatever was last right-clicked.
            Msg::Pick(pick) => {
                self.global.pick_midi_learn(pick);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let candidates = self.global.midi_learn_candidates().borrow().0.clone();

        // Nothing to ask about, which is every ordinary learn: the desk binds a
        // single candidate itself.
        if candidates.len() < 2 {
            return Html::default();
        }

        let link = ctx.link();

        let rows = candidates.into_iter().map(|candidate| {
            let held = controllers::held(&self.global, candidate.controller);

            let device = held
                .map(|held| controllers::label(candidate.controller, &held))
                .unwrap_or_else(|| candidate.controller.to_string());

            // The same words the mappings window uses, from the same function:
            // two spellings of one message would be two things to keep in step.
            let says = midi_mappings::listens_to(&self.l10n, device, candidate.trigger);
            let controller = candidate.controller;

            let onclick = link.callback(move |_: MouseEvent| Msg::Pick(Some(candidate.clone())));

            html! {
                <button
                    type="button"
                    class="menu-item"
                    data-test="midi-learn-pick"
                    data-controller={controller.to_string()}
                    {onclick}
                >
                    <span class="icon signal" aria-hidden="true" />
                    <span>{says}</span>
                </button>
            }
        });

        html! {
            <ContextMenu
                icon="signal"
                prompt={self.l10n.text("midi-learn-picker")}
                help={self.l10n.text("midi-learn-picker-hint")}
                anchor={ctx.props().anchor.clone()}
                on_close={link.callback(|()| Msg::Pick(None))}
            >
                <menu-group data-test="midi-learn-picker">
                    { for rows }
                </menu-group>
            </ContextMenu>
        }
    }
}
