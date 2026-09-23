use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Boundary {
    Take,
    Tap,
    Feed,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) boundary: Boundary,
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) fold: api::Fold,
    pub(crate) onchange: Callback<api::Fold>,
}

pub(crate) fn audio_mismatch(from: usize, to: usize) -> bool {
    from != 0 && to != 0 && from != to
}

#[function_component]
pub(crate) fn MismatchPolicy(props: &Props) -> Html {
    let l10n = crate::ctx::use_ctx::<L10n>();
    if !audio_mismatch(props.from, props.to) {
        return Html::default();
    }
    let (boundary, message, note, refuse, natural) = match props.boundary {
        Boundary::Take => (
            "take",
            "tracks-take-mismatch",
            "take-mismatch",
            "take-refuse",
            "take-fold",
        ),
        Boundary::Tap => (
            "tap",
            "tracks-tap-mismatch",
            "tap-mismatch",
            "tap-refuse",
            "tap-fold",
        ),
        Boundary::Feed => (
            "feed",
            "tracks-feed-mismatch",
            "feed-mismatch",
            "feed-refuse",
            "feed-fold",
        ),
    };
    let (title, label, icon) = if props.from > props.to {
        (
            "tracks-fold-down",
            "tracks-fold-down-label",
            "arrows-pointing-in",
        )
    } else {
        (
            "tracks-fold-up",
            "tracks-fold-up-label",
            "arrows-pointing-out",
        )
    };
    let choose = |fold| {
        let onchange = props.onchange.clone();
        Callback::from(move |_: MouseEvent| onchange.emit(fold))
    };
    html! {
        <menu-group data-test="track-mismatch-policy" data-boundary={boundary}>
            <menu-note data-test={note}>{l10n.msg(message, &args([("take", props.from.to_string()), ("track", props.to.to_string())]))}</menu-note>
            {menu_item("remove", refuse, l10n.text("tracks-fold-refuse").to_string(), l10n.text("tracks-fold-refuse-label").to_string(), html! { <icon name="no-symbol" /> }, Some(props.fold == api::Fold::Refuse), choose(api::Fold::Refuse))}
            {menu_item("source", natural, l10n.text(title).to_string(), l10n.text(label).to_string(), html! { <icon name={icon} /> }, Some(props.fold == api::Fold::Natural), choose(api::Fold::Natural))}
        </menu-group>
    }
}

#[cfg(test)]
mod tests {
    use super::audio_mismatch;
    #[test]
    fn only_two_known_audio_widths_can_offer_a_mismatch_policy() {
        assert!(audio_mismatch(1, 2));
        assert!(audio_mismatch(2, 1));
        for (from, to) in [(0, 0), (0, 2), (2, 0), (1, 1), (2, 2)] {
            assert!(!audio_mismatch(from, to));
        }
    }
}
