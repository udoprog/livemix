//! The internal device's queue lifecycle, independent of its clock provider.

use crate::SharedClient;
use crate::mixer::{Injection, PortIndex, Processor};

pub(crate) fn release(inject: &mut Option<Injection>, index: PortIndex, mixer: &mut Processor) {
    let Some(notes) = inject.as_mut().and_then(|inject| inject.take_notes(index)) else {
        return;
    };
    release_notes(mixer, index, &notes);
}

fn release_notes(mixer: &mut Processor, index: PortIndex, notes: &crate::mixer::Notes) {
    let id = mixer
        .input_channels
        .get(index)
        .and_then(|(slot, _)| mixer.inputs.get(slot))
        .map(|input| input.id);
    if let Some(id) = id {
        mixer.release_input_notes(id, notes);
    }
}

pub(crate) fn disconnect(inject: &mut Option<Injection>, mixer: &mut Processor) {
    if let Some(mut inject) = inject.take() {
        for (index, notes) in inject.retarget(Vec::new()) {
            release_notes(mixer, index, &notes);
        }
    }
}

pub(crate) fn reconcile(
    inject: &mut Option<Injection>,
    struck: Vec<PortIndex>,
    client: &SharedClient,
    mixer: &mut Processor,
) {
    // A moved rule keeps the reading end. A retired/replaced queue must first
    // release only the notes belonging to that old internal source.
    let replacement = if struck.is_empty() {
        None
    } else {
        client.shared().take_virtual_inject()
    };
    let retired = inject
        .as_ref()
        .is_some_and(|inject| !inject.source.has_writer());

    if let Some(inject) = inject.as_mut() {
        let keep = if replacement.is_some() || retired {
            Vec::new()
        } else {
            struck.clone()
        };
        for (index, notes) in inject.retarget(keep) {
            release_notes(mixer, index, &notes);
        }
    }
    if struck.is_empty() || retired {
        *inject = None;
    }
    if !struck.is_empty()
        && let Some(rx) = replacement
    {
        *inject = Some(Injection::new(struck, rx));
    }
}
