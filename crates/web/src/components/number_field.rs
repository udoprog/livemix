//! A number typed rather than chosen.

use core::fmt::Display;
use core::str::FromStr;

use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

/// What a typed number is: the range it is held to, what it is read in, and what
/// the number typed into it means as a value.
#[derive(Clone, PartialEq)]
pub(crate) struct Number<T> {
    value: AttrValue,
    min: AttrValue,
    max: AttrValue,
    step: Option<AttrValue>,
    unit: Option<AttrValue>,
    title: Option<AttrValue>,
    label: Option<AttrValue>,
    test: Option<AttrValue>,
    parse: Callback<String, Option<T>>,
}

impl<T> Number<T>
where
    T: Display + FromStr + PartialOrd + Copy + 'static,
{
    /// A value of its own kind, held to `min..=max`.
    pub(crate) fn new(value: Option<T>, min: T, max: T) -> Self {
        Self::over(value, min, max, |value| value)
    }
}

impl<T: 'static> Number<T> {
    /// A number that is not itself the value it stands for: a rate under an
    /// `Option`, where `Auto` is the answer beside it.
    pub(crate) fn over<N>(value: Option<N>, min: N, max: N, held: impl Fn(N) -> T + 'static) -> Self
    where
        N: Display + FromStr + PartialOrd + Copy + 'static,
    {
        Self {
            value: value.map(text).unwrap_or_default(),
            min: text(min),
            max: text(max),
            step: None,
            unit: None,
            title: None,
            label: None,
            test: None,
            parse: Callback::from(move |typed: String| {
                let value = typed.trim().parse::<N>().ok()?;
                (min <= value && value <= max).then(|| held(value))
            }),
        }
    }

    /// The same field, counting in `step` rather than in ones.
    pub(crate) fn step(self, step: impl Into<AttrValue>) -> Self {
        Self {
            step: Some(step.into()),
            ..self
        }
    }

    /// The same field, saying beside itself what it is read in.
    pub(crate) fn unit(self, unit: impl Into<AttrValue>) -> Self {
        Self {
            unit: Some(unit.into()),
            ..self
        }
    }

    /// The same field, saying what it is for.
    pub(crate) fn title(self, title: impl Into<AttrValue>) -> Self {
        Self {
            title: Some(title.into()),
            ..self
        }
    }

    /// The same field, named for a reader where nothing beside it names it.
    pub(crate) fn label(self, label: impl Into<AttrValue>) -> Self {
        Self {
            label: Some(label.into()),
            ..self
        }
    }

    /// The same field, answering to a name.
    pub(crate) fn test(self, test: impl Into<AttrValue>) -> Self {
        Self {
            test: Some(test.into()),
            ..self
        }
    }

    /// The same field, named after the picker it stands under where it has no
    /// name of its own: the answers are `select-option` and the field beside
    /// them is the picker's own name with `-custom` on it.
    pub(crate) fn under(self, picker: Option<&AttrValue>) -> Self {
        match (&self.test, picker) {
            (None, Some(picker)) => self.test(format!("{picker}-custom")),
            _ => self,
        }
    }

    /// What `typed` means, or nothing where it is not a number this field takes.
    pub(crate) fn read(&self, typed: &str) -> Option<T> {
        self.parse.emit(typed.to_owned())
    }

    /// Where a press beside the field takes it from `typed`, or from the value
    /// it was given where `typed` is not a number it takes: one step `up` or
    /// down, as text and as the value, or nothing where that leaves the range.
    /// An empty field steps up onto its least.
    pub(crate) fn nudge(&self, typed: &str, up: bool) -> Option<(AttrValue, T)> {
        let from = if self.read(typed).is_some() {
            typed
        } else {
            &self.value
        };

        let text = if from.trim().is_empty() {
            up.then(|| self.min.to_string())?
        } else {
            stepped(from, self.step.as_deref(), up)?
        };

        let value = self.read(&text)?;
        Some((AttrValue::from(text), value))
    }
}

/// `typed` moved by one `step` (ones where there is none), written to as
/// many places as the finer of the two, so a step of `0.05` does not come
/// out as `0.15000000000000002`. Worked in `f64` so that no integer it is
/// held in can overflow on the way; the field's own reading decides whether
/// the result is in range.
fn stepped(typed: &str, step: Option<&str>, up: bool) -> Option<String> {
    let step = step.unwrap_or("1").trim();
    let by = step
        .parse::<f64>()
        .ok()
        .filter(|by| by.is_finite() && *by > 0.0)?;
    let typed = typed.trim();
    let value = typed
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())?;
    let next = if up { value + by } else { value - by };
    let places = places(step).max(places(typed));
    Some(format!("{next:.places$}"))
}

fn places(number: &str) -> usize {
    number
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len())
}

/// **Which key answers for a typed number.** Enter and nothing else: a field
/// is left as often by tabbing on as by pressing anything, and a key that
/// committed on the way past would commit half a number.
fn commits(key: &str) -> bool {
    key == "Enter"
}

/// **Which keys step the field**, as the presses beside it do: up for
/// ArrowUp, down for ArrowDown.
fn steps(key: &str) -> Option<bool> {
    match key {
        "ArrowUp" => Some(true),
        "ArrowDown" => Some(false),
        _ => None,
    }
}

fn text(value: impl Display) -> AttrValue {
    AttrValue::from(value.to_string())
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    pub(crate) number: Number<T>,
    pub(crate) on_commit: Callback<T>,
    /// Draw as a soft field; off where the field stands in a menu.
    #[prop_or(true)]
    pub(crate) soft: bool,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// Classes on the field itself, beside the presses.
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// **What is typed is held here**, rather than read back off the value the field
/// was given. Yew writes a value it is handed straight into the field whenever
/// the two disagree, so a window that repaints while the field is being typed
/// into - an analyzer, which repaints every frame - would take back every
/// keystroke as it arrived.
///
/// A number the field does not take is kept and marked rather than put back,
/// for the same reason: what is put back is what the next repaint would type
/// over the top of, and a field that empties itself the moment it is cleared is
/// one nothing can be typed into.
///
/// A minus press stands before the field and a plus press after it, each
/// committing one step at once and disabled where its step would leave the
/// range, rather than clamping onto the bound.
#[function_component]
pub(crate) fn NumberField<T>(props: &Props<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
    let l10n = use_ctx::<Phrases>();
    let number = &props.number;
    let typed = use_state_eq(|| number.value.clone());

    {
        let typed = typed.clone();

        use_effect_with(number.value.clone(), move |value| typed.set(value.clone()));
    }

    let oninput = {
        let typed = typed.clone();

        Callback::from(move |e: InputEvent| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            typed.set(AttrValue::from(input.value()));
        })
    };

    // **Both ways of finishing with a field answer here.** A value that is
    // typed and then left behind, and a value that is typed and answered for
    // with Enter, are one act with one meaning; only what starts it differs.
    let commit = {
        let typed = typed.clone();
        let number = number.clone();
        let on_commit = props.on_commit.clone();

        Callback::from(move |input: web_sys::HtmlInputElement| {
            let value = input.value();

            typed.set(AttrValue::from(value.clone()));

            if let Some(commit) = number.read(&value) {
                on_commit.emit(commit);
            }
        })
    };

    let onchange = {
        let commit = commit.clone();

        Callback::from(move |e: Event| commit.emit(e.target_unchecked_into()))
    };

    let nudge = {
        let typed = typed.clone();
        let number = number.clone();
        let on_commit = props.on_commit.clone();

        Callback::from(move |up: bool| {
            if let Some((text, value)) = number.nudge(&typed, up) {
                typed.set(text);
                on_commit.emit(value);
            }
        })
    };

    // **Enter answers for the field where it stands.** Leaving it is the other
    // way and still works; a number typed and answered for was finished with,
    // and waiting for the hand to go somewhere else before it counts is a value
    // a person believes they have set and has not.
    let onkeydown = {
        let nudge = nudge.clone();

        Callback::from(move |e: KeyboardEvent| {
            let key = e.key();

            if let Some(up) = steps(&key) {
                e.prevent_default();
                nudge.emit(up);
                return;
            }

            if commits(&key) {
                commit.emit(e.target_unchecked_into());
            }
        })
    };

    let unread = !typed.is_empty() && number.read(&typed).is_none();

    let press = |up: bool| {
        let (icon, title, end) = if up {
            ("plus", "number-step-up", "inc")
        } else {
            ("minus", "number-step-down", "dec")
        };

        let disabled = props.disabled || number.nudge(&typed, up).is_none();
        let test = number
            .test
            .as_ref()
            .map(|test| AttrValue::from(format!("{test}-{end}")));
        let nudge = nudge.clone();

        html! {
            <button
                type="button"
                class={classes!(sockel::class::BUTTON, sockel::class::ICON, props.soft.then_some(class::SOFT_FIELD), disabled.then_some(class::DISABLED))}
                title={l10n.text(title)}
                data-test={test}
                {disabled}
                onclick={Callback::from(move |_: MouseEvent| nudge.emit(up))}
            >
                <icon name={icon} />
            </button>
        }
    };

    let field = html! {
        <span class={class::NUMBER_STEPPER}>
            {press(false)}
            <input
                class={classes!(class::INPUT_TEXT, props.soft.then_some(class::SOFT_FIELD), unread.then_some(class::INVALID), props.class.clone())}
                type="number"
                min={number.min.clone()}
                max={number.max.clone()}
                step={number.step.clone()}
                value={(*typed).clone()}
                data-test={number.test.clone()}
                title={number.title.clone()}
                aria-label={number.label.clone()}
                disabled={props.disabled}
                {oninput}
                {onchange}
                {onkeydown}
            />
            {press(true)}
        </span>
    };

    let Some(unit) = number.unit.clone() else {
        return field;
    };

    html! {
        <span class={class::INPUT_UNIT} title={number.title.clone()}>
            {field}
            <span class={class::INPUT_UNIT_MARK}>{unit}</span>
        </span>
    }
}

#[cfg(test)]
mod tests {
    use yew::AttrValue;

    use super::{Number, commits, stepped, steps};

    /// **Enter answers for the field, and nothing else does.** Tab leaves a
    /// field as surely as Enter finishes with one, and a number half typed
    /// when the hand moves on is not a number that was meant. The keypad's
    /// Enter is the same key by name and so answers too.
    #[test]
    fn enter_answers_for_a_typed_number_and_no_other_key_does() {
        assert!(commits("Enter"));

        for key in ["Tab", "Escape", "ArrowUp", "ArrowDown", "e", " "] {
            assert!(!commits(key), "{key} answered for the field");
        }
    }

    /// **A number outside the range is not a value at all.** The field is what
    /// stands between a typed depth and a plot drawn over a range nothing else
    /// in the application would ever ask for.
    #[test]
    fn a_number_outside_the_range_is_not_read() {
        let range = Number::new(Some(54u32), 30, 144);

        assert_eq!(range.read("66"), Some(66));
        assert_eq!(range.read(" 66 "), Some(66));
        assert_eq!(range.read("30"), Some(30));
        assert_eq!(range.read("144"), Some(144));
        assert_eq!(range.read("29"), None);
        assert_eq!(range.read("145"), None);
        assert_eq!(range.read(""), None);
        assert_eq!(range.read("-66"), None);
        assert_eq!(range.read("sixty six"), None);
    }

    /// **The number typed is not always the value it stands for**: a rate is one
    /// answer among others, and `Auto` is the one that is not a number.
    #[test]
    fn a_number_that_is_not_itself_the_value_is_held_as_one() {
        let rate = Number::over(Some(48_000u32), 8_000, 384_000, Some);

        assert_eq!(rate.read("44100"), Some(Some(44_100)));
        assert_eq!(rate.read("100"), None);
    }

    /// **A field is named after the picker it stands under**, so that a test
    /// reaches it without either side spelling the other's name out.
    #[test]
    fn a_field_with_no_name_takes_the_pickers() {
        let picker = AttrValue::from("analyzer-range");

        let named = Number::new(Some(54u32), 30, 144).under(Some(&picker));
        assert_eq!(named.test.as_deref(), Some("analyzer-range-custom"));

        let own = Number::new(Some(54u32), 30, 144)
            .test("clock-size-custom")
            .under(Some(&picker));
        assert_eq!(own.test.as_deref(), Some("clock-size-custom"));

        let alone = Number::new(Some(54u32), 30, 144).under(None);
        assert_eq!(alone.test, None);
    }

    /// **The presses step by the field's step, in ones where it has none.**
    #[test]
    fn a_press_steps_by_the_fields_step() {
        let ones = Number::new(Some(120u32), 20, 400);
        assert_eq!(ones.nudge("120", true), Some(("121".into(), 121)));
        assert_eq!(ones.nudge("120", false), Some(("119".into(), 119)));

        let fine = Number::new(Some(0.1f64), 0.05, 4.0).step("0.05");
        assert_eq!(fine.nudge("0.1", true), Some(("0.15".into(), 0.15)));
        assert_eq!(fine.nudge("0.1", false), Some(("0.05".into(), 0.05)));

        assert_eq!(stepped("120.5", None, true).as_deref(), Some("121.5"));
        assert_eq!(stepped("8", Some("0"), true), None);
    }

    /// **A press that would leave the range has nothing to do**, at the bound
    /// and short of it alike: it never clamps onto the bound and commits.
    #[test]
    fn a_press_never_leaves_the_range() {
        let port = Number::new(Some(1u16), 1, 65535);
        assert_eq!(port.nudge("1", false), None);
        assert_eq!(port.nudge("1", true), Some(("2".into(), 2)));
        assert_eq!(port.nudge("65535", true), None);
        assert_eq!(port.nudge("65535", false), Some(("65534".into(), 65534)));

        let tens = Number::new(Some(5u32), 0, 12).step("10");
        assert_eq!(tens.nudge("5", false), None);
        assert_eq!(tens.nudge("5", true), None);
        assert_eq!(tens.nudge("0", true), Some(("10".into(), 10)));
    }

    /// **A press steps from what the field shows where that is a number it
    /// takes**, and from the value it was given where it is not.
    #[test]
    fn a_press_steps_from_what_is_shown_or_else_the_value() {
        let beats = Number::new(Some(4u32), 1, 32);
        assert_eq!(beats.nudge("7", true), Some(("8".into(), 8)));
        assert_eq!(beats.nudge("99", true), Some(("5".into(), 5)));
        assert_eq!(beats.nudge("four", false), Some(("3".into(), 3)));

        let empty = Number::new(None, 1u32, 32);
        assert_eq!(empty.nudge("", true), Some(("1".into(), 1)));
        assert_eq!(empty.nudge("", false), None);
    }

    /// **The arrow keys step the field as the presses do**, and nothing else
    /// does.
    #[test]
    fn the_arrow_keys_step_the_field() {
        assert_eq!(steps("ArrowUp"), Some(true));
        assert_eq!(steps("ArrowDown"), Some(false));

        for key in ["Enter", "Tab", "ArrowLeft", "PageUp"] {
            assert_eq!(steps(key), None, "{key} stepped the field");
        }
    }
}
