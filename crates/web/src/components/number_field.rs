//! A number typed rather than chosen.

use core::fmt::Display;
use core::str::FromStr;

use yew::prelude::*;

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
}

/// **Which key answers for a typed number.** Enter and nothing else: a field
/// is left as often by tabbing on as by pressing anything, and a key that
/// committed on the way past would commit half a number.
fn commits(key: &str) -> bool {
    key == "Enter"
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
#[function_component]
pub(crate) fn NumberField<T>(props: &Props<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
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

    // **Enter answers for the field where it stands.** Leaving it is the other
    // way and still works; a number typed and answered for was finished with,
    // and waiting for the hand to go somewhere else before it counts is a value
    // a person believes they have set and has not.
    let onkeydown = Callback::from(move |e: KeyboardEvent| {
        if !commits(&e.key()) {
            return;
        }

        commit.emit(e.target_unchecked_into());
    });

    let unread = !typed.is_empty() && number.read(&typed).is_none();

    let field = html! {
        <input
            class={classes!("input-text", props.soft.then_some("soft-field"), unread.then_some("invalid"))}
            type="number"
            min={number.min.clone()}
            max={number.max.clone()}
            step={number.step.clone()}
            value={(*typed).clone()}
            data-test={number.test.clone()}
            title={number.title.clone()}
            {oninput}
            {onchange}
            {onkeydown}
        />
    };

    let Some(unit) = number.unit.clone() else {
        return field;
    };

    html! {
        <label class="input-unit" title={number.title.clone()}>
            {field}
            <span class="input-unit-mark">{unit}</span>
        </label>
    }
}

#[cfg(test)]
mod tests {
    use yew::AttrValue;

    use super::{Number, commits};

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
}
