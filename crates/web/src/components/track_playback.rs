use api::{ConfigField, Insertion, TrackFeed, TrackId, TrackTarget};
use yew::prelude::*;

use crate::Global;
use crate::components::config::menu_tap_glyph;
use crate::components::strip_select::strip_name;
use crate::components::{Face, Point, Select, feed_choices, insertion_choices, point_has_audio};
use crate::ctx::use_ctx;
use crate::l10n::L10n;
use crate::state::use_changes;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) track_id: TrackId,
    #[prop_or(AttrValue::Static("track-playback-target"))]
    pub(crate) target_test: AttrValue,
    #[prop_or(AttrValue::Static("track-playback-point"))]
    pub(crate) point_test: AttrValue,
}

/// Playback on the recording source keeps its own point; an explicit channel
/// owns its feed point. Neither half changes where the lane records from.
#[function_component]
pub(crate) fn TrackPlayback(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<L10n>();
    use_changes(|on| global.on_tracks(on));
    use_changes(|on| global.on_ports(on));
    use_changes(|on| global.on_buses(on));
    let Some(track) = global.tracks().borrow().get(&props.track_id).cloned() else {
        return Html::default();
    };
    let current = track
        .feed
        .map_or(track.playback_insertion, |feed| feed.insertion)
        .to_tap();
    let disabled = !point_has_audio(&global, &track, Point::Feed);
    let target = track.feed.map(|feed| feed.target);
    let target_label = target.map(|target| AttrValue::from(strip_name(&global, &l10n, target)));
    let target_aria = format!(
        "{}: {}",
        l10n.text("track-playback-destination"),
        target_label
            .clone()
            .unwrap_or_else(|| AttrValue::from(l10n.text("tracks-feed-tap").to_string()))
    );
    let onchange_target = {
        let global = global.clone();
        let id = props.track_id;
        Callback::from(move |target: Option<TrackTarget>| {
            global.set_track_feed(
                id,
                target.map(|target| TrackFeed {
                    target,
                    insertion: current,
                }),
            );
        })
    };
    let onchange_point = {
        let global = global.clone();
        let id = props.track_id;
        Callback::from(move |insertion: Insertion| match target {
            Some(target) => global.set_track_feed(id, Some(TrackFeed { target, insertion })),
            None => global.set_track_config(
                id,
                ConfigField::PlaybackInsertion.key(),
                api::Value::i64(insertion.to_stored()),
            ),
        })
    };
    let title = AttrValue::from(format!(
        "{}: {}",
        l10n.text("track-playback-point"),
        l10n.text(current.label())
    ));
    let button = point_button(current, title, props.point_test.clone());
    html! {
        <span class="segmented track-route">
            <Select<Option<TrackTarget>> current={target} current_label={target_label}
                options={feed_choices(&global, &l10n)} prompt={l10n.text("track-playback-destination")}
                test={props.target_test.clone()} aria_label={target_aria} onchange={onchange_target} />
            <Select<Insertion> {current} {disabled} {button}
                options={insertion_choices(&l10n, Insertion::ALL)} prompt={l10n.text("track-playback-point")}
                test={props.point_test.clone()} onchange={onchange_point} />
        </span>
    }
}

/// **The insertion point beside a track's strip picker**, drawn as its glyph
/// alone: the source row and the playback row both end in this one button.
pub(crate) fn point_button(
    current: Insertion,
    title: AttrValue,
    test: AttrValue,
) -> Callback<Face, Html> {
    Callback::from(move |face: Face| {
        html! {
            <button type="button" class="btn route-point" ref={face.anchor}
                title={title.clone()} aria-label={title.clone()} aria-haspopup="menu"
                aria-expanded={face.open.to_string()} disabled={face.disabled}
                data-test={test.clone()} data-point={current.short()} onclick={face.onclick}>
                {menu_tap_glyph(current)}
            </button>
        }
    })
}
