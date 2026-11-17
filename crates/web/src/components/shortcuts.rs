//! Every shortcut, gesture and command the desk offers, as one searchable list.
//!
//! **The catalogue is data.** A binding is an entry with a name of its own, a
//! group, the chords that ask for it and a reading, rather than a row written
//! out in markup. Letting somebody change a binding later is then a change to
//! [`Binding`] and to the one row that draws it, and not a rewrite of the page.

use plinth::{Align, Gap, Justify, cluster};
use yew::prelude::*;

use crate::class;
use crate::components::{EntityTable, Note, form};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

/// Where a binding is used, which is how the catalogue is grouped: a hand looks
/// for a gesture by what it was doing at the time, not by which key it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Area {
    Transport,
    Timeline,
    Notes,
    Mixer,
    Effects,
    Windows,
    Menus,
}

impl Area {
    const ALL: [Self; 7] = [
        Self::Transport,
        Self::Timeline,
        Self::Notes,
        Self::Mixer,
        Self::Effects,
        Self::Windows,
        Self::Menus,
    ];

    /// The message this group is named by.
    fn label(self) -> &'static str {
        match self {
            Self::Transport => "shortcuts-area-transport",
            Self::Timeline => "shortcuts-area-timeline",
            Self::Notes => "shortcuts-area-notes",
            Self::Mixer => "shortcuts-area-mixer",
            Self::Effects => "shortcuts-area-effects",
            Self::Windows => "shortcuts-area-windows",
            Self::Menus => "shortcuts-area-menus",
        }
    }
}

/// A key held down for as long as the gesture lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    Ctrl,
    Shift,
    Alt,
}

impl Held {
    fn label(self) -> &'static str {
        match self {
            Self::Ctrl => "shortcuts-held-ctrl",
            Self::Shift => "shortcuts-held-shift",
            Self::Alt => "shortcuts-held-alt",
        }
    }
}

/// What the hand does, once whatever is held is held. A letter is its own
/// reading in every language and a named key is not, which is why they are two
/// variants rather than one string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    Key(&'static str),
    Letter(&'static str),
    Press,
    DoublePress,
    RightPress,
    MiddlePress,
    Drag,
    Wheel,
    WheelAcross,
}

/// The mouse button an act is made with, lit on its glyph.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Left,
    Right,
    Wheel,
}

impl Act {
    /// The button, or nothing for an act made on the keyboard.
    fn button(self) -> Option<Button> {
        match self {
            Self::Key(_) | Self::Letter(_) => None,
            Self::Press | Self::DoublePress | Self::Drag => Some(Button::Left),
            Self::RightPress => Some(Button::Right),
            Self::MiddlePress | Self::Wheel | Self::WheelAcross => Some(Button::Wheel),
        }
    }

    fn spell(self, l10n: &Phrases) -> AttrValue {
        match self {
            Self::Key(key) => l10n.text(key).into(),
            Self::Letter(letter) => AttrValue::from(letter),
            Self::Press => l10n.text("shortcuts-act-press").into(),
            Self::DoublePress => l10n.text("shortcuts-act-double-press").into(),
            Self::RightPress => l10n.text("shortcuts-act-right-press").into(),
            Self::MiddlePress => l10n.text("shortcuts-act-middle-press").into(),
            Self::Drag => l10n.text("shortcuts-act-drag").into(),
            Self::Wheel => l10n.text("shortcuts-act-wheel").into(),
            Self::WheelAcross => l10n.text("shortcuts-act-wheel-across").into(),
        }
    }
}

/// What a chord is made *on* — the thing under the hand when the gesture
/// happens.
///
/// Two chords holding the same keys and making the same move are still two
/// gestures when they land on different things, and until the chord carries
/// that difference a rebinding cannot tell moving a take from trimming its
/// edge: both are a bare drag. Most bindings are made on no particular thing,
/// so [`On::Anywhere`] is what `Chord::new` answers, and it spells as
/// nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum On {
    Anywhere,
    EmptySpace,
    Take,
    TakeEdge,
    LaneHead,
    Editor,
}

impl On {
    /// The reading, and nothing where the chord is not made on anything in
    /// particular — the row then says only what is held and what is done.
    fn spell(self, l10n: &Phrases) -> Option<AttrValue> {
        match self {
            Self::Anywhere => None,
            Self::EmptySpace => Some(l10n.text("shortcuts-on-empty-space").into()),
            Self::Take => Some(l10n.text("shortcuts-on-take").into()),
            Self::TakeEdge => Some(l10n.text("shortcuts-on-take-edge").into()),
            Self::LaneHead => Some(l10n.text("shortcuts-on-lane-head").into()),
            Self::Editor => Some(l10n.text("shortcuts-on-editor").into()),
        }
    }
}

/// One way of asking for a thing: what is held, what is done while it is, and
/// what it is done on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chord {
    held: &'static [Held],
    act: Act,
    on: On,
}

impl Chord {
    const fn new(held: &'static [Held], act: Act) -> Self {
        Self {
            held,
            act,
            on: On::Anywhere,
        }
    }

    /// A chord made on a particular thing — the difference between moving a
    /// take and trimming its edge, which one `Act` does not carry.
    const fn on(held: &'static [Held], act: Act, on: On) -> Self {
        Self { held, act, on }
    }

    /// The chord as it is read: what is held first, in the order a hand takes
    /// them, what is done at the end, and what it is done on where that
    /// narrows it.
    fn spell(&self, l10n: &Phrases) -> String {
        let mut out = String::new();

        for held in self.held {
            out.push_str(&l10n.text(held.label()));
            out.push_str(" + ");
        }

        out.push_str(&self.act.spell(l10n));

        if let Some(on) = self.on.spell(l10n) {
            out.push_str(", ");
            out.push_str(&on);
        }

        out
    }

    /// The chord drawn as keys and mouse presses.
    fn view(&self, l10n: &Phrases) -> Html {
        let act = match self.act.button() {
            Some(button) => html! {
                <span class={class::MOUSE_ACT}>
                    {mouse_glyph(button)}
                    <span>{self.act.spell(l10n)}</span>
                </span>
            },
            None => html! { <kbd class={class::KEY}>{self.act.spell(l10n)}</kbd> },
        };

        html! {
            <span class={class::CHORD}>
                {for self.held.iter().map(|held| html! { <kbd class={class::KEY}>{l10n.text(held.label())}</kbd> })}
                {act}
                if let Some(on) = self.on.spell(l10n) {
                    <span class={class::CHORD_ON}>{on}</span>
                }
            </span>
        }
    }
}

/// A mouse outline with the button the act is made with lit.
fn mouse_glyph(button: Button) -> Html {
    let lit = match button {
        Button::Left => {
            html! { <path class={class::MOUSE_LIT} d="M6 1.6A4.4 4.4 0 0 0 1.6 6H6z" /> }
        }
        Button::Right => {
            html! { <path class={class::MOUSE_LIT} d="M6 1.6A4.4 4.4 0 0 1 10.4 6H6z" /> }
        }
        Button::Wheel => {
            html! { <rect class={class::MOUSE_LIT} x="5.1" y="2.6" width="1.8" height="3" rx="0.9" /> }
        }
    };

    html! {
        <svg class={class::MOUSE_GLYPH} viewBox="0 0 12 16" aria-hidden="true">
            <rect class={class::MOUSE_BODY} x="1" y="1" width="10" height="14" rx="5" />
            <path class={class::MOUSE_BODY} d="M6 1v5M1 6h10" />
            {lit}
        </svg>
    }
}

/// One thing a hand can do.
///
/// `id` is the name anything pointing at this binding uses, and it stays put
/// when the wording or the grouping moves; a stored rebinding would be keyed by
/// it. `chords` is a list because several are often the same act asked for two
/// ways, and because taking one away is what a rebinding does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) id: &'static str,
    pub(crate) area: Area,
    pub(crate) chords: &'static [Chord],
    pub(crate) description: &'static str,
}

const CTRL: &[Held] = &[Held::Ctrl];
const SHIFT: &[Held] = &[Held::Shift];
const ALT: &[Held] = &[Held::Alt];
const CTRL_SHIFT: &[Held] = &[Held::Ctrl, Held::Shift];
const ALT_SHIFT: &[Held] = &[Held::Alt, Held::Shift];
const BARE: &[Held] = &[];

/// Everything a hand can ask for that is not a button it can see.
pub(crate) const BINDINGS: &[Binding] = &[
    Binding {
        id: "play",
        area: Area::Transport,
        chords: &[Chord::new(BARE, Act::Key("shortcuts-key-space"))],
        description: "shortcuts-play",
    },
    Binding {
        id: "record",
        area: Area::Transport,
        chords: &[Chord::new(BARE, Act::Letter("R"))],
        description: "shortcuts-record",
    },
    Binding {
        id: "to-start",
        area: Area::Transport,
        chords: &[Chord::new(BARE, Act::Key("shortcuts-key-home"))],
        description: "shortcuts-to-start",
    },
    Binding {
        id: "to-end",
        area: Area::Transport,
        chords: &[Chord::new(BARE, Act::Key("shortcuts-key-end"))],
        description: "shortcuts-to-end",
    },
    Binding {
        id: "undo",
        area: Area::Transport,
        chords: &[Chord::new(CTRL, Act::Letter("Z"))],
        description: "shortcuts-undo",
    },
    Binding {
        id: "redo",
        area: Area::Transport,
        chords: &[
            Chord::new(CTRL_SHIFT, Act::Letter("Z")),
            Chord::new(CTRL, Act::Letter("Y")),
        ],
        description: "shortcuts-redo",
    },
    Binding {
        id: "pick-take",
        area: Area::Timeline,
        chords: &[Chord::new(BARE, Act::Press)],
        description: "shortcuts-pick-take",
    },
    Binding {
        id: "add-take",
        area: Area::Timeline,
        chords: &[Chord::new(SHIFT, Act::Press), Chord::new(CTRL, Act::Press)],
        description: "shortcuts-add-take",
    },
    Binding {
        id: "sweep-takes",
        area: Area::Timeline,
        chords: &[Chord::on(BARE, Act::Drag, On::EmptySpace)],
        description: "shortcuts-sweep-takes",
    },
    Binding {
        id: "move-take",
        area: Area::Timeline,
        chords: &[Chord::on(BARE, Act::Drag, On::Take)],
        description: "shortcuts-move-take",
    },
    Binding {
        id: "copy-take",
        area: Area::Timeline,
        chords: &[Chord::on(CTRL, Act::Drag, On::Take)],
        description: "shortcuts-copy-take",
    },
    Binding {
        id: "trim-take",
        area: Area::Timeline,
        chords: &[Chord::on(BARE, Act::Drag, On::TakeEdge)],
        description: "shortcuts-trim-take",
    },
    Binding {
        id: "move-lane",
        area: Area::Timeline,
        chords: &[Chord::on(BARE, Act::Drag, On::LaneHead)],
        description: "shortcuts-move-lane",
    },
    Binding {
        id: "seek",
        area: Area::Timeline,
        chords: &[Chord::new(BARE, Act::Press)],
        description: "shortcuts-seek",
    },
    Binding {
        id: "cut",
        area: Area::Timeline,
        chords: &[Chord::new(BARE, Act::Press)],
        description: "shortcuts-cut",
    },
    Binding {
        id: "zoom-time",
        area: Area::Timeline,
        chords: &[Chord::new(BARE, Act::Wheel)],
        description: "shortcuts-zoom-time",
    },
    Binding {
        id: "pan-time",
        area: Area::Timeline,
        chords: &[
            Chord::new(BARE, Act::MiddlePress),
            Chord::new(CTRL, Act::Wheel),
            Chord::new(BARE, Act::WheelAcross),
        ],
        description: "shortcuts-pan-time",
    },
    Binding {
        id: "remove",
        area: Area::Timeline,
        chords: &[
            Chord::new(BARE, Act::Key("shortcuts-key-delete")),
            Chord::new(BARE, Act::Key("shortcuts-key-backspace")),
        ],
        description: "shortcuts-remove",
    },
    Binding {
        id: "copy",
        area: Area::Timeline,
        chords: &[Chord::new(CTRL, Act::Letter("C"))],
        description: "shortcuts-copy",
    },
    Binding {
        id: "paste",
        area: Area::Timeline,
        chords: &[Chord::new(CTRL, Act::Letter("V"))],
        description: "shortcuts-paste",
    },
    Binding {
        id: "restack",
        area: Area::Timeline,
        chords: &[
            Chord::new(BARE, Act::Key("shortcuts-key-up")),
            Chord::new(BARE, Act::Key("shortcuts-key-down")),
        ],
        description: "shortcuts-restack",
    },
    Binding {
        id: "let-go",
        area: Area::Timeline,
        chords: &[Chord::new(BARE, Act::Key("shortcuts-key-escape"))],
        description: "shortcuts-let-go",
    },
    Binding {
        id: "draw-note",
        area: Area::Notes,
        chords: &[Chord::on(BARE, Act::Press, On::Editor)],
        description: "shortcuts-draw-note",
    },
    Binding {
        id: "open-take",
        area: Area::Timeline,
        chords: &[Chord::on(BARE, Act::DoublePress, On::Take)],
        description: "shortcuts-open-take",
    },
    Binding {
        id: "move-note",
        area: Area::Notes,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-move-note",
    },
    Binding {
        id: "trim-note",
        area: Area::Notes,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-trim-note",
    },
    Binding {
        id: "add-note",
        area: Area::Notes,
        chords: &[Chord::new(SHIFT, Act::Press), Chord::new(CTRL, Act::Press)],
        description: "shortcuts-add-note",
    },
    Binding {
        id: "velocity",
        area: Area::Notes,
        chords: &[Chord::new(ALT, Act::Drag)],
        description: "shortcuts-velocity",
    },
    Binding {
        id: "sweep-notes",
        area: Area::Notes,
        chords: &[Chord::new(ALT, Act::Drag)],
        description: "shortcuts-sweep-notes",
    },
    Binding {
        id: "pick-all-notes",
        area: Area::Notes,
        chords: &[Chord::new(CTRL, Act::Letter("A"))],
        description: "shortcuts-pick-all-notes",
    },
    Binding {
        id: "zoom-pitch",
        area: Area::Notes,
        chords: &[
            Chord::new(ALT, Act::Wheel),
            Chord::on(BARE, Act::Wheel, On::Editor),
        ],
        description: "shortcuts-zoom-pitch",
    },
    Binding {
        id: "pan-pitch",
        area: Area::Notes,
        chords: &[Chord::new(ALT_SHIFT, Act::Wheel)],
        description: "shortcuts-pan-pitch",
    },
    Binding {
        id: "set-level",
        area: Area::Mixer,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-set-level",
    },
    Binding {
        id: "fine",
        area: Area::Mixer,
        chords: &[Chord::new(SHIFT, Act::Drag)],
        description: "shortcuts-fine",
    },
    Binding {
        id: "reset",
        area: Area::Mixer,
        chords: &[Chord::new(BARE, Act::DoublePress)],
        description: "shortcuts-reset",
    },
    Binding {
        id: "reset-fader",
        area: Area::Mixer,
        chords: &[Chord::new(SHIFT, Act::Press)],
        description: "shortcuts-reset-fader",
    },
    Binding {
        id: "fader-bottom",
        area: Area::Mixer,
        chords: &[Chord::new(CTRL, Act::Press)],
        description: "shortcuts-fader-bottom",
    },
    Binding {
        id: "nudge",
        area: Area::Mixer,
        chords: &[Chord::new(BARE, Act::Wheel)],
        description: "shortcuts-nudge",
    },
    Binding {
        id: "nudge-fine",
        area: Area::Mixer,
        chords: &[Chord::new(SHIFT, Act::Wheel)],
        description: "shortcuts-nudge-fine",
    },
    Binding {
        id: "step-keys",
        area: Area::Mixer,
        chords: &[Chord::new(BARE, Act::Key("shortcuts-key-arrows"))],
        description: "shortcuts-step-keys",
    },
    Binding {
        id: "page-keys",
        area: Area::Mixer,
        chords: &[
            Chord::new(BARE, Act::Key("shortcuts-key-page-up")),
            Chord::new(BARE, Act::Key("shortcuts-key-page-down")),
        ],
        description: "shortcuts-page-keys",
    },
    Binding {
        id: "move-range",
        area: Area::Mixer,
        chords: &[
            Chord::new(BARE, Act::Drag),
            Chord::new(BARE, Act::Key("shortcuts-key-arrows")),
        ],
        description: "shortcuts-move-range",
    },
    Binding {
        id: "move-effect",
        area: Area::Effects,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-move-effect",
    },
    Binding {
        id: "copy-effect",
        area: Area::Effects,
        chords: &[Chord::new(SHIFT, Act::Drag)],
        description: "shortcuts-copy-effect",
    },
    Binding {
        id: "reset-setting",
        area: Area::Effects,
        chords: &[Chord::new(BARE, Act::DoublePress)],
        description: "shortcuts-reset-setting",
    },
    Binding {
        id: "band-move",
        area: Area::Effects,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-band-move",
    },
    Binding {
        id: "band-width",
        area: Area::Effects,
        chords: &[Chord::new(BARE, Act::Wheel)],
        description: "shortcuts-band-width",
    },
    Binding {
        id: "band-toggle",
        area: Area::Effects,
        chords: &[Chord::new(BARE, Act::DoublePress)],
        description: "shortcuts-band-toggle",
    },
    Binding {
        id: "band-add",
        area: Area::Effects,
        chords: &[Chord::new(BARE, Act::DoublePress)],
        description: "shortcuts-band-add",
    },
    Binding {
        id: "move-window",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-move-window",
    },
    Binding {
        id: "move-tab",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-move-tab",
    },
    Binding {
        id: "maximize",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::DoublePress)],
        description: "shortcuts-maximize",
    },
    Binding {
        id: "close-window",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::MiddlePress)],
        description: "shortcuts-close-window",
    },
    Binding {
        id: "share-room",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-share-room",
    },
    Binding {
        id: "share-evenly",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::DoublePress)],
        description: "shortcuts-share-evenly",
    },
    Binding {
        id: "move-cell",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-move-cell",
    },
    Binding {
        id: "resize-cell",
        area: Area::Windows,
        chords: &[Chord::new(BARE, Act::Drag)],
        description: "shortcuts-resize-cell",
    },
    Binding {
        id: "open-menu",
        area: Area::Menus,
        chords: &[Chord::new(BARE, Act::RightPress)],
        description: "shortcuts-open-menu",
    },
    Binding {
        id: "walk-menu",
        area: Area::Menus,
        chords: &[Chord::new(BARE, Act::Key("shortcuts-key-arrows"))],
        description: "shortcuts-walk-menu",
    },
    Binding {
        id: "close-menu",
        area: Area::Menus,
        chords: &[Chord::new(BARE, Act::Key("shortcuts-key-escape"))],
        description: "shortcuts-close-menu",
    },
];

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Whether the window holding this has the room to lay a binding beside
    /// what it does, which is the form's answer rather than this table's.
    #[prop_or_default]
    pub(crate) narrow: bool,
}

/// One binding, laid out ready to draw and to search: the search matches what
/// is on the page rather than the keys behind it, so a reading and a chord
/// spelled in the desk's own language are both found.
struct Row {
    description: AttrValue,
    chords: Html,
    hay: String,
}

/// **Every shortcut, gesture and command, grouped by where it is used and
/// narrowed by what is typed.**
///
/// Each binding is a joined row: what it does, then its chords at the end of
/// the same cell, which wrap under the wording where the window is too narrow
/// to hold both.
#[function_component]
pub(crate) fn Shortcuts(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();
    let query = use_state(String::new);

    let oninput = {
        let query = query.clone();

        Callback::from(move |e: InputEvent| {
            let Some(field) = e.target_dyn_into::<web_sys::HtmlInputElement>() else {
                return;
            };

            query.set(field.value());
        })
    };

    let onclear = {
        let query = query.clone();
        Callback::from(move |_: MouseEvent| query.set(String::new()))
    };

    let needle = query.trim().to_lowercase();
    let empty = needle.is_empty();

    let groups = Area::ALL.into_iter().filter_map(|area| {
        let heading = l10n.text(area.label());
        let group = heading.to_lowercase();

        let rows = BINDINGS
            .iter()
            .filter(|binding| binding.area == area)
            .map(|binding| {
                let description = l10n.text(binding.description);

                let spelled = binding
                    .chords
                    .iter()
                    .map(|chord| chord.spell(&l10n))
                    .collect::<Vec<_>>()
                    .join(", ");

                let hay = format!("{description}\u{1}{spelled}\u{1}{group}").to_lowercase();

                let chords = binding
                    .chords
                    .iter()
                    .enumerate()
                    .map(|(n, chord)| {
                        html! {
                            <>
                                if n > 0 {
                                    <span class={class::CHORD_OR}>{l10n.text("shortcuts-or")}</span>
                                }
                                {chord.view(&l10n)}
                            </>
                        }
                    })
                    .collect::<Html>();

                Row {
                    description: description.into(),
                    chords,
                    hay,
                }
            })
            .filter(|row| empty || row.hay.contains(&needle))
            .map(|row| {
                html! {
                    <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} data-test="shortcuts-row">
                        <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::JOINED_CELL, class::SHORTCUTS_CELL)}>
                            <span class={class::SHORTCUTS_DOES}>{row.description}</span>
                            <span class={class::SHORTCUTS_CHORD}>{row.chords}</span>
                        </div>
                    </div>
                }
            })
            .collect::<Vec<_>>();

        if rows.is_empty() {
            return None;
        }

        Some(html! {
            <>
            <div class={classes!(class::SECTION_LABEL, class::SHORTCUTS_GROUP)} data-test="shortcuts-group">{heading}</div>
            {for rows}
            </>
        })
    });

    let groups = groups.collect::<Vec<_>>();
    let nothing = groups.is_empty();

    html! {
        <div class={form::class(props.narrow)}>
            <Note
                text={l10n.text("shortcuts-hint")}
                detail={l10n.text("shortcuts-hint-detail")}
            />

            <span class={classes!(class::JOINED, class::FORM_WIDE)}>
                <input
                    type="search"
                    class={classes!(class::INPUT_TEXT, class::FILL, class::SOFT_FIELD)}
                    data-test="shortcuts-search"
                    placeholder={l10n.text("shortcuts-search")}
                    title={l10n.text("shortcuts-search-hint")}
                    value={query.to_string()}
                    {oninput}
                />

                <button
                    type="button"
                    class={classes!(plinth::class::BUTTON, plinth::class::ICON, empty.then_some(class::DISABLED))}
                    data-test="shortcuts-search-clear"
                    disabled={empty}
                    title={l10n.text("shortcuts-search-clear")}
                    onclick={onclear}
                >
                    <icon name="backspace" />
                </button>
            </span>

            <EntityTable
                class={class::JOINED_LIST}
                test="shortcuts-table"
                empty={nothing.then(|| l10n.text("shortcuts-none"))}
                empty_test="shortcuts-none"
            >
                {for groups}
            </EntityTable>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{Act, Area, BINDINGS, On};

    /// **Every binding is named once**, because the name is what a stored
    /// rebinding would be keyed by and two rows answering to one key is a
    /// setting that lands on whichever was read last.
    #[test]
    fn a_binding_is_named_once() {
        let mut seen = Vec::new();

        for binding in BINDINGS {
            assert!(
                !seen.contains(&binding.id),
                "{} is the name of two bindings",
                binding.id
            );

            seen.push(binding.id);
        }
    }

    /// **A binding asks for something**, since a row spelling no chord at all
    /// says a thing can be done without saying how.
    #[test]
    fn a_binding_spells_at_least_one_chord() {
        for binding in BINDINGS {
            assert!(
                !binding.chords.is_empty(),
                "{} is bound to nothing",
                binding.id
            );
        }
    }

    /// **The timeline's bare drags are told apart by what they are made
    /// on.** Moving a take, trimming its edge and reordering a lane by its
    /// head are all one `Act::Drag` wide, and a rebinding keyed on the chord
    /// alone could not separate them — so no bare drag may stand in that
    /// area, and no two of them may be made on the same thing.
    #[test]
    fn the_timeline_drags_name_what_they_are_made_on() {
        let mut seen: Vec<(On, &str)> = Vec::new();

        for binding in BINDINGS
            .iter()
            .filter(|binding| binding.area == Area::Timeline)
        {
            for chord in binding.chords {
                if chord.act != Act::Drag || !chord.held.is_empty() {
                    continue;
                }

                assert_ne!(
                    chord.on,
                    On::Anywhere,
                    "{} is a bare drag, told apart from the others by nothing",
                    binding.id
                );

                assert!(
                    !seen.iter().any(|(on, _)| *on == chord.on),
                    "{} and {} are both made on {:?}",
                    seen.iter().find(|(on, _)| *on == chord.on).unwrap().1,
                    binding.id,
                    chord.on
                );

                seen.push((chord.on, binding.id));
            }
        }
    }

    /// **Every group holds something.** A heading is only drawn where its rows
    /// survive the search, so an empty group is not visible on the page: this
    /// is what says one was left behind rather than deliberately emptied.
    #[test]
    fn every_group_holds_a_binding() {
        for area in Area::ALL {
            assert!(
                BINDINGS.iter().any(|binding| binding.area == area),
                "{area:?} holds no bindings"
            );
        }
    }
}
