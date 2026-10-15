//! What one named Mackie Control control is called, for the two windows that
//! name one.

use api::{McuControl, McuGroup, McuKind};

use crate::l10n::{Phrases, args};

/// What one named MCU control is called, in words.
pub(crate) fn name(l10n: &Phrases, mcu: McuControl) -> String {
    let kind = l10n.text(kind_key(mcu.kind));

    if mcu.is_master() {
        return l10n.msg("midi-mcu-master", &args([("kind", kind.to_string())]));
    }

    if !mcu.numbered() {
        return kind.to_string();
    }

    l10n.msg(
        "midi-mcu-strip",
        &args([
            ("kind", kind.to_string()),
            ("strip", (mcu.strip + 1).to_string()),
        ]),
    )
}

/// The same control moved onto a kind that may have fewer of it, with the strip
/// brought back into range.
pub(crate) fn clamped(mcu: McuControl) -> McuControl {
    McuControl {
        strip: mcu.strip.min(mcu.kind.count().saturating_sub(1)),
        ..mcu
    }
}

/// The l10n key naming one MCU control kind. A `match` rather than a formatted
/// key, for the reason the mode's own is one: a kind added later is a compile
/// error here rather than a string nobody notices is missing.
pub(crate) fn kind_key(kind: McuKind) -> &'static str {
    match kind {
        McuKind::Fader => "midi-mcu-fader",
        McuKind::VPot => "midi-mcu-vpot",
        McuKind::Jog => "midi-mcu-jog",
        McuKind::RecArm => "midi-mcu-rec-arm",
        McuKind::Solo => "midi-mcu-solo",
        McuKind::Mute => "midi-mcu-mute",
        McuKind::Select => "midi-mcu-select",
        McuKind::VPotPress => "midi-mcu-vpot-press",
        McuKind::AssignTrack => "midi-mcu-assign-track",
        McuKind::AssignSend => "midi-mcu-assign-send",
        McuKind::AssignPan => "midi-mcu-assign-pan",
        McuKind::AssignPlugin => "midi-mcu-assign-plugin",
        McuKind::AssignEq => "midi-mcu-assign-eq",
        McuKind::AssignInstrument => "midi-mcu-assign-instrument",
        McuKind::BankLeft => "midi-mcu-bank-left",
        McuKind::BankRight => "midi-mcu-bank-right",
        McuKind::ChannelLeft => "midi-mcu-channel-left",
        McuKind::ChannelRight => "midi-mcu-channel-right",
        McuKind::Flip => "midi-mcu-flip",
        McuKind::GlobalView => "midi-mcu-global-view",
        McuKind::NameValue => "midi-mcu-name-value",
        McuKind::SmpteBeats => "midi-mcu-smpte-beats",
        McuKind::Function => "midi-mcu-function",
        McuKind::ViewMidi => "midi-mcu-view-midi",
        McuKind::ViewInputs => "midi-mcu-view-inputs",
        McuKind::ViewAudio => "midi-mcu-view-audio",
        McuKind::ViewInstrument => "midi-mcu-view-instrument",
        McuKind::ViewAux => "midi-mcu-view-aux",
        McuKind::ViewBusses => "midi-mcu-view-busses",
        McuKind::ViewOutputs => "midi-mcu-view-outputs",
        McuKind::ViewUser => "midi-mcu-view-user",
        McuKind::Shift => "midi-mcu-shift",
        McuKind::Option => "midi-mcu-option",
        McuKind::Control => "midi-mcu-control",
        McuKind::Alt => "midi-mcu-alt",
        McuKind::ReadOff => "midi-mcu-read-off",
        McuKind::Write => "midi-mcu-write",
        McuKind::Trim => "midi-mcu-trim",
        McuKind::Touch => "midi-mcu-touch",
        McuKind::Latch => "midi-mcu-latch",
        McuKind::Group => "midi-mcu-group",
        McuKind::Save => "midi-mcu-save",
        McuKind::Undo => "midi-mcu-undo",
        McuKind::Cancel => "midi-mcu-cancel",
        McuKind::Enter => "midi-mcu-enter",
        McuKind::Marker => "midi-mcu-marker",
        McuKind::Nudge => "midi-mcu-nudge",
        McuKind::Cycle => "midi-mcu-cycle",
        McuKind::Drop => "midi-mcu-drop",
        McuKind::Replace => "midi-mcu-replace",
        McuKind::Click => "midi-mcu-click",
        McuKind::SoloAll => "midi-mcu-solo-all",
        McuKind::Rewind => "midi-mcu-rewind",
        McuKind::FastForward => "midi-mcu-fast-forward",
        McuKind::Stop => "midi-mcu-stop",
        McuKind::Play => "midi-mcu-play",
        McuKind::Record => "midi-mcu-record",
        McuKind::Up => "midi-mcu-up",
        McuKind::Down => "midi-mcu-down",
        McuKind::Left => "midi-mcu-left",
        McuKind::Right => "midi-mcu-right",
        McuKind::Zoom => "midi-mcu-zoom",
        McuKind::Scrub => "midi-mcu-scrub",
        McuKind::UserSwitchA => "midi-mcu-user-switch-a",
        McuKind::UserSwitchB => "midi-mcu-user-switch-b",
        McuKind::FaderTouch => "midi-mcu-fader-touch",
    }
}

/// The l10n key naming one block of the controller; see [`kind_key`].
pub(crate) fn group_key(group: McuGroup) -> &'static str {
    match group {
        McuGroup::Strip => "midi-mcu-group-strip",
        McuGroup::Assign => "midi-mcu-group-assign",
        McuGroup::Bank => "midi-mcu-group-bank",
        McuGroup::View => "midi-mcu-group-view",
        McuGroup::Display => "midi-mcu-group-display",
        McuGroup::Function => "midi-mcu-group-function",
        McuGroup::Modifier => "midi-mcu-group-modifier",
        McuGroup::Automation => "midi-mcu-group-automation",
        McuGroup::Utility => "midi-mcu-group-utility",
        McuGroup::Transport => "midi-mcu-group-transport",
        McuGroup::Navigation => "midi-mcu-group-navigation",
    }
}
