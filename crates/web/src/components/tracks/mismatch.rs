use super::*;
use plinth::{Gap, stack};

use crate::class;
use crate::components::Block;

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
    /// Drawn as a row of a settings form rather than of a menu.
    #[prop_or_default]
    pub(crate) form: bool,
}

pub(crate) fn audio_mismatch(from: usize, to: usize) -> bool {
    from != 0 && to != 0 && from != to
}

/// **Whether a track plays across a channel mismatch.** Silence, or summing
/// down or spreading across, whichever way the widths differ.
#[function_component]
pub(crate) fn MismatchPolicy(props: &Props) -> Html {
    let l10n = crate::ctx::use_ctx::<Phrases>();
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
    let (refuse_title, refuse_label) = match props.boundary {
        Boundary::Tap => (
            "tracks-fold-refuse-record",
            "tracks-fold-refuse-record-label",
        ),
        Boundary::Take | Boundary::Feed => ("tracks-fold-refuse", "tracks-fold-refuse-label"),
    };
    let message = l10n.msg(
        message,
        &args([
            ("take", props.from.to_string()),
            ("track", props.to.to_string()),
        ]),
    );

    let choose = |fold| {
        let onchange = props.onchange.clone();
        Callback::from(move |_: MouseEvent| onchange.emit(fold))
    };

    if props.form {
        let refuse = Block::new(class::CHOICE, refuse, l10n.text(refuse_title))
            .icon("no-symbol")
            .body(html! { <span>{l10n.text(refuse_label)}</span> })
            .pressed(props.fold == api::Fold::Refuse)
            .onclick(choose(api::Fold::Refuse));
        let natural = Block::new(class::CHOICE, natural, l10n.text(title))
            .icon(icon)
            .body(html! { <span>{l10n.text(label)}</span> })
            .pressed(props.fold == api::Fold::Natural)
            .onclick(choose(api::Fold::Natural));

        return html! {
            <div class={class::FORM_FIELD} data-test="track-mismatch-policy" data-boundary={boundary}>
                <div class={stack(Gap::Snug)}>
                    <span class={class::FORM_HINT}>{message}</span>
                    <block-row class={classes!(class::SEGMENTED, class::FIXED, class::CHOICE_TRACK)}>
                        {refuse.render()}
                        {natural.render()}
                    </block-row>
                </div>
            </div>
        };
    }

    html! {
        <menu-group data-test="track-mismatch-policy" data-boundary={boundary}>
            <menu-note data-test={note}>{message}</menu-note>
            {MenuRow::new(refuse, "no-symbol", l10n.text(refuse_title), l10n.text(refuse_label), choose(api::Fold::Refuse))
                .choice(props.fold == api::Fold::Refuse)
                .render()}
            {MenuRow::new(natural, icon, l10n.text(title), l10n.text(label), choose(api::Fold::Natural))
                .choice(props.fold == api::Fold::Natural)
                .render()}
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
