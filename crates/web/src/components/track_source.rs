use api::{ChannelMap, Insertion, TrackId, TrackTarget};
use yew::prelude::*;

use crate::Global;
use crate::components::strip_select::strip_name;
use crate::components::{Point, RoutePicker, point_has_audio, source_choices};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::state::use_changes;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) track_id: TrackId,
    #[prop_or(AttrValue::Static("lane-source"))]
    pub(crate) target_test: AttrValue,
    #[prop_or(AttrValue::Static("lane-source-point"))]
    pub(crate) point_test: AttrValue,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// **Where a track records from and where along that strip**, drawn the way
/// [`TrackPlayback`](super::TrackPlayback) draws where it plays back. Only
/// strips are offered, so a track is never its own source.
#[function_component]
pub(crate) fn TrackSource(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();
    use_changes(|on| global.on_tracks(on));
    use_changes(|on| global.on_ports(on));
    use_changes(|on| global.on_buses(on));
    let Some(track) = global.tracks().borrow().get(&props.track_id).cloned() else {
        return Html::default();
    };
    let current = track.insertion.to_tap();
    let disabled = !point_has_audio(&global, &track, Point::Tap);
    let target_label = AttrValue::from(match track.target {
        Some(target) => strip_name(&global, &l10n, target),
        None => l10n.text("tracks-source-none").to_string(),
    });
    let target_aria = format!("{}: {}", l10n.text("track-recording-source"), target_label);
    let onchange_target = {
        let global = global.clone();
        let id = props.track_id;
        let insertion = track.insertion;
        Callback::from(move |target: Option<TrackTarget>| {
            if target.is_some() {
                global.set_track_tap(id, target, insertion, ChannelMap::AUTO);
            }
        })
    };
    let onchange_point = {
        let global = global.clone();
        let id = props.track_id;
        let (target, channels) = (track.target, track.channels);
        Callback::from(move |insertion: Insertion| {
            global.set_track_tap(id, target, insertion, channels);
        })
    };
    html! {
        <RoutePicker<Option<TrackTarget>>
            target={track.target}
            target_label={Some(target_label)}
            target_aria={AttrValue::from(target_aria)}
            targets={source_choices(&global, &l10n)}
            target_prompt={l10n.text("track-recording-source")}
            target_test={props.target_test.clone()}
            ontarget={onchange_target}
            point={current}
            point_prompt={l10n.text("track-recording-point")}
            point_test={props.point_test.clone()}
            onpoint={onchange_point}
            point_disabled={disabled}
            class={props.class.clone()} />
    }
}
