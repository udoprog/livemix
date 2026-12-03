use sockel::{Align, ClusterProps, Gap, Justify};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) recording_id: api::RecordingId,
    #[prop_or_default]
    pub(crate) compact: bool,
}

#[function_component(RecordingProgress)]
pub(crate) fn recording_progress(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();
    let redraw = use_force_update();
    use_effect_with(global.clone(), move |global| {
        let listener =
            global.on_recording_operations(Callback::from(move |()| redraw.force_update()));
        move || drop(listener)
    });

    let Some(operation) = global.recording_operation(props.recording_id) else {
        return Html::default();
    };
    if operation.outcome.is_some() {
        return Html::default();
    }
    let measured = operation.progress.filter(|p| p.total_frames > 0);
    if props.compact && measured.is_none() {
        return Html::default();
    }
    let saving = measured.is_some_and(|p| p.frames >= p.total_frames);
    let label = l10n.text(if saving {
        "recording-operation-saving"
    } else {
        match operation.action {
            api::RecordingHistoryAction::Checked => "recording-operation-checking",
            api::RecordingHistoryAction::Repaired => "recording-operation-repairing",
            api::RecordingHistoryAction::Rebuilt => "recording-operation-rebuilding",
            api::RecordingHistoryAction::Retired => "recording-operation-removing",
            api::RecordingHistoryAction::Restored => "recording-operation-restoring",
            api::RecordingHistoryAction::Renamed => "recording-operation-renaming",
            api::RecordingHistoryAction::Relinked => "recording-operation-relinking",
            api::RecordingHistoryAction::Converted => "recording-operation-converting",
        }
    });
    let value = measured
        .map(|p| (100.0 * p.frames.min(p.total_frames) as f64 / p.total_frames as f64).to_string());

    html! {
        <div class={classes!(ClusterProps { gap: Gap::Medium, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::RECORDING_PROGRESS)} data-test="recording-progress" data-recording-id={props.recording_id.to_string()} aria-busy="true">
            if !props.compact { <span>{label.clone()}</span> }
            if operation.progress.is_some() {
                <progress class={class::RECORDING_PROGRESS_BAR} max="100" value={value} aria-label={label} />
            } else {
                <icon name="arrow-path" class={classes!(class::INLINE, class::LIBRARY_SPINNER)} aria-hidden="true" />
            }
            if let Some(value) = measured.filter(|_| !saving) {
                <span>{format!("{}%", (u128::from(value.frames.min(value.total_frames)) * 100) / u128::from(value.total_frames))}</span>
            }
        </div>
    }
}
