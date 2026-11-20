//! One button showing the answer, with the rest behind it.

use yew::prelude::*;

use crate::class;
use crate::components::{ControlAddress, Number, NumberField};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::ContextMenu;

/// One answer a [`Select`] offers.
#[derive(Clone, PartialEq)]
pub(crate) struct Choice<T> {
    pub(crate) value: T,
    pub(crate) label: AttrValue,
    pub(crate) glyph: Option<Html>,
    pub(crate) key: Option<AttrValue>,
    pub(crate) hint: Option<AttrValue>,
    /// The answer that is happening now, which is not the same as the one the
    /// menu is set to: a mapping may be reading a value nobody chose.
    pub(crate) live: bool,
    /// The heading this answer stands under, for a list long enough to want
    /// sections rather than one run. Answers keep whatever order the caller
    /// gave them; a heading is drawn once, the first time a new one is seen.
    pub(crate) group: Option<AttrValue>,
}

impl<T> Choice<T> {
    pub(crate) fn new(value: T, label: impl Into<AttrValue>) -> Self {
        Self {
            value,
            label: label.into(),
            glyph: None,
            key: None,
            hint: None,
            live: false,
            group: None,
        }
    }

    /// Mark this answer as one that is happening now; see [`Choice::live`].
    pub(crate) fn live(mut self) -> Self {
        self.live = true;
        self
    }

    /// The same answer, drawn with a picture of itself.
    pub(crate) fn glyph(self, glyph: Html) -> Self {
        Self {
            glyph: Some(glyph),
            ..self
        }
    }

    /// The same answer, answering to a name.
    pub(crate) fn key(self, key: impl Into<AttrValue>) -> Self {
        Self {
            key: Some(key.into()),
            ..self
        }
    }

    /// The same answer, saying what it does.
    pub(crate) fn hint(self, hint: impl Into<AttrValue>) -> Self {
        Self {
            hint: Some(hint.into()),
            ..self
        }
    }

    /// The same answer, standing under a heading.
    pub(crate) fn group(self, group: impl Into<AttrValue>) -> Self {
        Self {
            group: Some(group.into()),
            ..self
        }
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    pub(crate) current: T,
    pub(crate) options: Vec<Choice<T>>,
    /// The face label for a current value that is intentionally not an option.
    /// This keeps transient values visible without making them selectable.
    #[prop_or_default]
    pub(crate) current_label: Option<AttrValue>,
    pub(crate) prompt: AttrValue,
    #[prop_or_default]
    pub(crate) aria_label: Option<AttrValue>,
    /// Whether the menu the button opens says what it is. Nothing here heads
    /// the button itself, which says only its current answer either way. False
    /// where the caller has already said it, a section heading above the
    /// button being the usual reason.
    #[prop_or(true)]
    pub(crate) menu_headed: bool,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<T>,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) button: Option<Callback<Face, Html>>,
    /// Whether the answer cannot be given here. The button is drawn and says
    /// why, rather than going away: a control that is absent one moment and
    /// present the next is harder to find again than one that is greyed.
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// The answer that is not on the list, for a set that is only nearly
    /// closed: a field under the answers taking any number in its range. See
    /// [`Number`].
    #[prop_or_default]
    pub(crate) custom: Option<Number<T>>,
    #[prop_or_default]
    pub(crate) extra: Option<Callback<Callback<()>, Html>>,
    /// Draw the button as a soft field; off where the select stands in a
    /// menu or a bar rather than a form.
    #[prop_or(true)]
    pub(crate) soft: bool,
    /// Grow the button into the room beside it; off where it should keep the
    /// width of its answer, as in a bar with a spacer.
    #[prop_or(true)]
    pub(crate) fill: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
    /// Custom properties for the field, such as the colour of what it holds.
    #[prop_or_default]
    pub(crate) style: Option<AttrValue>,
}

/// What a caller drawing its own button is handed: everything the ordinary one
/// is drawn from.
#[derive(Clone, PartialEq)]
pub(crate) struct Face {
    pub(crate) open: bool,
    pub(crate) disabled: bool,
    pub(crate) onclick: Callback<MouseEvent>,
    pub(crate) anchor: NodeRef,
}

#[function_component]
pub(crate) fn Select<T>(props: &Props<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
    let open = use_state(|| false);
    let anchor = use_node_ref();

    let onclick = {
        let open = open.clone();

        use_callback(props.disabled, move |_: MouseEvent, disabled| {
            if !*disabled {
                open.set(true);
            }
        })
    };

    let on_close = {
        let open = open.clone();
        use_callback((), move |(), ()| open.set(false))
    };

    let on_choose = {
        let open = open.clone();

        use_callback(props.onchange.clone(), move |value, onchange| {
            open.set(false);
            onchange.emit(value);
        })
    };

    let current = props
        .options
        .iter()
        .find(|choice| choice.value == props.current);
    let current_label = face_label(current, props.current_label.as_ref());

    let rows = choices(&props.current, &props.options, on_choose.clone(), false);

    let button = match &props.button {
        Some(draw) => draw.emit(Face {
            open: *open,
            disabled: props.disabled,
            onclick,
            anchor: anchor.clone(),
        }),
        None => {
            let face = match current.and_then(|choice| choice.glyph.clone()) {
                Some(glyph) => html! {
                    <span class={class::VALUE_SELECT_FACE}>
                        {glyph}
                        <span class={class::TRUNCATE}>{for current_label}</span>
                    </span>
                },
                // An empty label would make sockel draw an icon-only square.
                None => html! { {current_label.unwrap_or_else(|| AttrValue::from("\u{a0}"))} },
            };

            // sockel's Button has no `style`: the attribute list carries it.
            let attributes = [
                props.style.clone().map(|style| ("style", style)),
                props
                    .address
                    .map(|a| ("data-control", AttrValue::from(a.to_string()))),
            ];

            html! {
                <sockel::Button
                    class={classes!(class::VALUE_SELECT, props.fill.then_some(class::FILL), props.soft.then_some(class::SOFT_FIELD), props.class.clone(), props.disabled.then_some(class::DISABLED))}
                    icon={html! { <icon name="chevron-down" class={class::VALUE_SELECT_GLYPH} /> }}
                    trailing=true
                    spread=true
                    node_ref={anchor.clone()}
                    label={props.aria_label.clone()}
                    haspopup="menu"
                    expanded={*open}
                    disabled={props.disabled}
                    data={attributes.into_iter().flatten().collect::<Vec<_>>()}
                    testid={props.test.clone()}
                    title={props.prompt.clone()}
                    {onclick}
                >
                    {face}
                </sockel::Button>
            }
        }
    };

    html! {
        <>
            {button}

            if *open && !props.disabled {
                <ContextMenu
                    glyph={props.menu_headed.then(|| current.and_then(|choice| choice.glyph.clone())).flatten()}
                    prompt={props.menu_headed.then(|| props.prompt.clone())}
                    help={props.menu_headed.then(|| props.help.clone()).flatten()}
                    {anchor}
                    {on_close}
                >
                    {rows}

                    if let Some(number) = &props.custom {
                        <menu-item class={class::MENU_FORM}>
                            <NumberField<T>
                                number={number.clone().under(props.test.as_ref())}
                                soft=false
                                on_commit={on_choose.clone()}
                            />
                        </menu-item>
                    }

                    {props.extra.as_ref().map(|draw| draw.emit({
                        let open = open.clone();
                        Callback::from(move |()| open.set(false))
                    }))}
                </ContextMenu>
            }
        </>
    }
}

/// The button keeps an out-of-list current value readable, while an offered
/// choice always owns its own label.
fn face_label<T>(current: Option<&Choice<T>>, fallback: Option<&AttrValue>) -> Option<AttrValue> {
    current
        .map(|choice| choice.label.clone())
        .or_else(|| fallback.cloned())
}

/// The list of answers itself, as the run of rows a menu holds.
pub(crate) fn include_current<T>(
    options: &mut Vec<Choice<T>>,
    current: T,
    label: impl Into<AttrValue>,
    key: impl Into<AttrValue>,
) where
    T: Ord + Clone,
{
    if options.iter().any(|choice| choice.value == current) {
        return;
    }

    let at = options.partition_point(|choice| choice.value < current);
    options.insert(at, Choice::new(current, label).key(key));
}

/// **The list of answers, split into the sections the caller grouped them
/// into.** Every [`Choice`] keeps the order it was given in; a section is a
/// run of consecutive answers sharing one [`Choice::group`], its heading
/// drawn once, the first time that group is seen. A caller that never sets
/// `group` gets exactly the single flat `<menu-group>` this always drew. No
/// answers at all draws [`NoChoices`] instead, so a picker that comes up empty
/// says so rather than opening onto its header alone.
pub(crate) fn choices<T>(
    current: &T,
    options: &[Choice<T>],
    on_change: Callback<T>,
    page: bool,
) -> Html
where
    T: PartialEq + Clone + 'static,
{
    if options.is_empty() {
        return html! { <NoChoices /> };
    }

    let row = |choice: &Choice<T>| {
        let active = &choice.value == current;
        let value = choice.value.clone();
        let on_change = on_change.clone();

        html! {
            <sockel::MenuItem
                class={classes!(
                    active.then_some(class::ACTIVE),
                    choice.glyph.is_some().then_some(class::MENU_CHOICE),
                    (choice.glyph.is_some() && page).then_some(class::PAGE),
                    choice.live.then_some(class::LIVE),
                )}
                pressed={Some(active)}
                testid="select-option"
                data={choice.key.clone().into_iter().map(|key| ("data-choice", key)).collect::<Vec<_>>()}
                title={choice.hint.clone()}
                onclick={Callback::from(move |_: MouseEvent| on_change.emit(value.clone()))}
            >
                <span class={class::MENU_LINE}>
                    {choice.glyph.clone()}
                    <span>{choice.label.clone()}</span>
                </span>
            </sockel::MenuItem>
        }
    };

    let mut sections = Vec::new();
    let mut heading: Option<AttrValue> = options[0].group.clone();
    let mut rows = Vec::new();

    for choice in options {
        if choice.group != heading {
            let finished = std::mem::replace(&mut heading, choice.group.clone());
            sections.push((finished, std::mem::take(&mut rows)));
        }

        rows.push(row(choice));
    }

    sections.push((heading, rows));

    sections
        .into_iter()
        .map(|(heading, rows)| {
            html! {
                <>
                    if let Some(heading) = heading {
                        <menu-label>{heading}</menu-label>
                    }
                    <menu-group>{ for rows }</menu-group>
                </>
            }
        })
        .collect::<Html>()
}

/// The one line every picker shows when it has no answers to offer. It is the
/// same wherever it appears: which picker is empty, and why, is for the window
/// around it to say.
#[function_component]
fn NoChoices() -> Html {
    let l10n = use_ctx::<Phrases>();

    html! {
        <menu-note data-test="select-empty">{l10n.text("select-empty")}</menu-note>
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, face_label, include_current};
    use yew::AttrValue;

    fn sizes(values: &[u32]) -> Vec<Choice<u32>> {
        values
            .iter()
            .map(|&value| Choice::new(value, value.to_string()))
            .collect()
    }

    /// **A typed answer goes on the list, in the place a reader would look for
    /// it.** The button names its answer by looking it up, so this is what stands
    /// between a typed value and a control that has apparently forgotten its
    /// setting.
    #[test]
    fn an_answer_that_is_not_offered_is_added_in_order() {
        let mut options = sizes(&[16, 128, 256, 512]);
        include_current(&mut options, 300, "300", "300");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [16, 128, 256, 300, 512]);
    }

    /// And one that *is* offered is left exactly where it was, rather than drawn
    /// twice.
    #[test]
    fn an_answer_already_on_the_list_is_not_added_again() {
        let mut options = sizes(&[16, 128, 256]);
        include_current(&mut options, 128, "128", "128");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [16, 128, 256]);
    }

    /// The ends, which is where an off-by-one in the insertion point would show.
    #[test]
    fn an_answer_past_either_end_lands_at_that_end() {
        let mut options = sizes(&[16, 128]);
        include_current(&mut options, 8, "8", "8");
        include_current(&mut options, 8192, "8192", "8192");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [8, 16, 128, 8192]);
    }

    /// **`None` sorts first**, which is what puts a rate of `Auto` above every
    /// number rather than between two of them. The clock page relies on it: Auto
    /// is drawn as the first answer and a typed rate has to land below it.
    #[test]
    fn nothing_chosen_sorts_above_every_choice() {
        let mut options = vec![
            Choice::new(None, "auto"),
            Choice::new(Some(44_100), "44100"),
            Choice::new(Some(48_000), "48000"),
        ];

        include_current(&mut options, Some(37_800), "37800", "37800");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [None, Some(37_800), Some(44_100), Some(48_000)]);
    }

    #[test]
    fn an_unlisted_current_value_uses_the_face_label_without_becoming_a_choice() {
        let choice = Choice::new(60, "1m");
        let custom = AttrValue::from("1m 30s");

        assert_eq!(face_label::<u32>(None, Some(&custom)), Some(custom.clone()));
        assert_eq!(face_label(Some(&choice), Some(&custom)), Some("1m".into()));
    }
}
