use yew::prelude::*;

use crate::Global;
use crate::ctx::use_ctx;
use crate::l10n::L10n;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) recording_id: api::RecordingId,
}

#[function_component(RecordingProgress)]
pub(crate) fn recording_progress(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<L10n>();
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
    let saving = measured.is_some_and(|p| p.frames >= p.total_frames);
    let label = l10n.text(if saving {
        "recording-operation-saving"
    } else {
        "recording-operation-rebuilding"
    });
    let value = measured
        .map(|p| (100.0 * p.frames.min(p.total_frames) as f64 / p.total_frames as f64).to_string());

    html! {
        <div class="recording-progress" data-test="recording-progress" data-recording-id={props.recording_id.to_string()} aria-busy="true">
            <span>{label.clone()}</span>
            <progress max="100" value={value} aria-label={label} />
            if let Some(value) = measured.filter(|_| !saving) {
                <span>{format!("{}%", (u128::from(value.frames.min(value.total_frames)) * 100) / u128::from(value.total_frames))}</span>
            }
        </div>
    }
}
