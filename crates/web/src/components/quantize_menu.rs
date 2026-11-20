//! What Quantize puts a note on, which is the same question the grid answers
//! and is asked here in the same two modes: an interval in clock time, or a
//! note value counted against the grid's tempo.
//!
//! **It is a second answer rather than a reading of the first.** A grid drawn
//! every beat is still a grid somebody quantizes sixteenths against, and a
//! press whose interval could only be inferred from the lines on screen is a
//! press nobody can aim. Whichever of the two modes the grid is in is the one
//! this offers; the other is drawn and greyed, so the pair reads the same way
//! round as the grid's own menu.

use api::{NoteValue, TracksConfig};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{Choice, Number, Select, grid_label, include_current};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};
use crate::ui::ContextMenu;

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    SetSpacing(f64),
    SetDivision(u32),
    SetTriplet(bool),
    Follow,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) anchor: NodeRef,
    #[prop_or_default]
    pub(crate) at: Option<(f64, f64)>,
    pub(crate) onclose: Callback<()>,
}

pub(crate) struct QuantizeMenu {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _config: Listener<Change<api::ConfigKey>>,
}

impl Component for QuantizeMenu {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let _config = global.on_config(ctx.link().callback(|_| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _config,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        let current = self.global.tracks_config();
        let mut next = current.clone();

        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                return true;
            }
            Msg::Changed => return true,
            Msg::SetSpacing(spacing) => next.quantize_grid = Some(spacing),
            Msg::SetDivision(division) => {
                next.quantize_note = Some(NoteValue {
                    division,
                    ..current.note_value()
                });
            }
            Msg::SetTriplet(triplet) => {
                next.quantize_note = Some(NoteValue {
                    triplet,
                    ..current.note_value()
                });
            }
            // Both are let go, whichever mode the grid is in. The answer that
            // is not in force is still an answer somebody gave, and leaving it
            // standing would put it back the moment the grid changed mode.
            Msg::Follow => {
                next.quantize_note = None;
                next.quantize_grid = None;
            }
        }

        if next == current {
            return false;
        }

        if let Some(payload) = next.encode() {
            self.global
                .set_config(TracksConfig::KEY, payload, TracksConfig::SCOPE);
        }

        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let config = self.global.tracks_config();

        let musical = config.is_musical();
        let following = config.quantize_note.is_none() && config.quantize_grid.is_none();

        let follow = html! {
            <>
                <menu-note>{self.l10n.text("tracks-quantize-follow-hint")}</menu-note>
                <menu-group>
                    <sockel::MenuItem
                        class={classes!(following.then_some(class::ACTIVE))}
                        testid="quantize-follow"
                        onclick={link.callback(|_: MouseEvent| Msg::Follow)}
                    >
                        {self.l10n.text("tracks-quantize-follow")}
                    </sockel::MenuItem>
                </menu-group>
            </>
        };

        let spacing = config.quantize_spacing();

        let mut stops = TracksConfig::GRIDS
            .into_iter()
            .map(|grid| Choice::new(grid, grid_label(grid)).key(grid_label(grid)))
            .collect::<Vec<_>>();

        // The interval in force is on the list even where it is not one of the
        // stops, so the button reads it rather than reading blank: with nothing
        // chosen it is the grid's own spacing, and that is any number somebody
        // typed into the grid's field. Sorted by hand rather than through
        // `include_current`, which wants a total order and seconds are `f64`.
        if !stops.iter().any(|stop| stop.value == spacing) {
            let at = stops.partition_point(|stop| stop.value < spacing);
            stops.insert(
                at,
                Choice::new(spacing, grid_label(spacing)).key(grid_label(spacing)),
            );
        }

        let custom = Number::new(
            Some(spacing),
            TracksConfig::MIN_GRID,
            TracksConfig::MAX_GRID,
        )
        .step("0.05")
        .title(self.l10n.text("tracks-quantize-custom"))
        .unit(self.l10n.text("unit-seconds"));

        let note = config.note_value();

        let mut values = NoteValue::DIVISIONS
            .into_iter()
            .map(|division| {
                Choice::new(division, value_label(&self.l10n, division, false))
                    .key(division.to_string())
            })
            .collect::<Vec<_>>();

        include_current(
            &mut values,
            note.division,
            value_label(&self.l10n, note.division, false),
            note.division.to_string(),
        );

        let subdivision = |triplet: bool, test, label, hint| {
            html! {
                <sockel::MenuItem
                    class={classes!((note.triplet == triplet).then_some(class::ACTIVE))}
                    disabled={!musical}
                    testid={test}
                    title={self.l10n.text(hint)}
                    onclick={link.callback(move |_: MouseEvent| Msg::SetTriplet(triplet))}
                >
                    {self.l10n.text(label)}
                </sockel::MenuItem>
            }
        };

        html! {
            <ContextMenu
                icon="view-columns"
                prompt={self.l10n.text("tracks-quantize-grid")}
                help={self.l10n.text("tracks-quantize-grid-hint")}
                anchor={ctx.props().anchor.clone()}
                at={ctx.props().at}
                on_close={ctx.props().onclose.clone()}
            >
                {follow}

                <menu-label>{self.l10n.text("tracks-grid-seconds")}</menu-label>
                <menu-item class={class::MENU_FORM}>
                    <Select<f64>
                        soft=false
                        current={spacing}
                        options={stops}
                        prompt={self.l10n.text("tracks-quantize-spacing")}
                        help={self.l10n.text("tracks-quantize-spacing-hint")}
                        onchange={link.callback(Msg::SetSpacing)}
                        disabled={musical}
                        test="quantize-spacing"
                        custom={Some(custom)} />
                </menu-item>

                <menu-label>{self.l10n.text("tracks-grid-beats")}</menu-label>
                <menu-item class={class::MENU_FORM}>
                    <Select<u32>
                        soft=false
                        current={note.division}
                        options={values}
                        prompt={self.l10n.text("tracks-quantize-note")}
                        help={self.l10n.text("tracks-quantize-note-hint")}
                        onchange={link.callback(Msg::SetDivision)}
                        disabled={!musical}
                        test="quantize-note" />
                </menu-item>

                <menu-label>{self.l10n.text("tracks-quantize-subdivision")}</menu-label>
                <menu-group>
                    {subdivision(
                        false,
                        "quantize-straight",
                        "tracks-quantize-straight",
                        "tracks-quantize-straight-hint",
                    )}
                    {subdivision(
                        true,
                        "quantize-triplet",
                        "tracks-quantize-triplet",
                        "tracks-quantize-triplet-hint",
                    )}
                </menu-group>
            </ContextMenu>
        }
    }
}

/// **A note value said the way a musician says it**, which is why the two
/// coarse ones are named rather than written as a fraction: nobody calls a
/// whole note a one-over-one.
fn value_label(l10n: &Phrases, division: u32, triplet: bool) -> String {
    let key = match triplet {
        true => "tracks-quantize-value-triplet",
        false => "tracks-quantize-value",
    };

    l10n.msg(key, &args([("division", division)]))
}

/// **What Quantize will actually put a note on, in words**, for the control
/// that opens this menu and for the press itself: a note value where the grid
/// is counting beats, and an interval in clock time where it is not.
pub(crate) fn quantize_label(l10n: &Phrases, config: &TracksConfig) -> String {
    if config.is_musical() {
        let note = config.note_value();
        return value_label(l10n, note.division, note.triplet);
    }

    grid_label(config.quantize_spacing())
}

#[cfg(test)]
mod tests {
    use api::{NoteValue, Tempo, TracksConfig};

    use super::{quantize_label, value_label};
    use crate::l10n::Locale;

    /// **A note value is read the way it is written on a stave**, which is what
    /// makes it a choice a musician can make without translating it: a fraction
    /// of a whole note, and the word triplet where three of them fill the space
    /// of two.
    #[test]
    fn a_note_value_reads_as_a_musician_says_it() {
        let l10n = crate::l10n::phrases(Locale::EN_US);

        for (division, straight, triplet) in [
            (1, "Whole note", "Whole-note triplet"),
            (2, "Half note", "Half-note triplet"),
            (4, "1/4 note", "1/4-note triplet"),
            (8, "1/8 note", "1/8-note triplet"),
            (16, "1/16 note", "1/16-note triplet"),
            (32, "1/32 note", "1/32-note triplet"),
            (64, "1/64 note", "1/64-note triplet"),
        ] {
            assert_eq!(value_label(&l10n, division, false), straight);
            assert_eq!(value_label(&l10n, division, true), triplet);
        }
    }

    /// **The reading beside the press says what the press will do**, which is
    /// the whole reason it is there: a grid drawn every beat says nothing about
    /// whether quantize lands on sixteenths.
    #[test]
    fn the_reading_says_the_interval_the_press_will_use() {
        let l10n = crate::l10n::phrases(Locale::EN_US);

        let clock = TracksConfig {
            grid: Some(0.25),
            ..TracksConfig::default()
        };

        assert_eq!(quantize_label(&l10n, &clock), "250ms");

        assert_eq!(
            quantize_label(
                &l10n,
                &TracksConfig {
                    quantize_grid: Some(2.0),
                    ..clock.clone()
                }
            ),
            "2s"
        );

        let musical = TracksConfig {
            tempo: Some(Tempo::default()),
            ..clock.clone()
        };

        assert_eq!(
            quantize_label(&l10n, &musical),
            "1/4 note",
            "a tempo grid quantizes to its own beat until it is told otherwise"
        );

        assert_eq!(
            quantize_label(
                &l10n,
                &TracksConfig {
                    quantize_note: Some(NoteValue {
                        division: 8,
                        triplet: true,
                    }),
                    ..musical
                }
            ),
            "1/8-note triplet"
        );
    }
}
