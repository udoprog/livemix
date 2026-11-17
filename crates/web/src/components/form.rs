//! What a settings row *is*, said once.

use yew::prelude::*;

use crate::class;
use crate::components::{Choice, Number, Select};
use crate::l10n::Phrases;
use crate::ui::Help;

/// How narrow a form has to get before a value drops under its label instead of
/// being squeezed beside it. A form here is paragraphs of explanation, and what
/// is left of one squeezed in beside a value cannot be read at all, which is
/// worse than the value dropping under its label.
pub(crate) const NARROW_BELOW: f64 = 30.0 * 16.0;

/// The class a form wears, which says whether it has the room to lay a value
/// beside its label. Both windows holding one read it from here, so a value
/// that drops in the settings drops in a strip's settings at the same width.
pub(crate) fn class(narrow: bool) -> Classes {
    classes!(class::FORM, narrow.then_some(class::NARROW))
}

/// The class a form wears whose rows read a value back beside their control:
/// two columns more than a plain one, for the reading and for anything standing
/// beside it. A plugin's parameters are the rows that do, and wearing the same
/// grid as every other form is what puts their labels on the same line as the
/// name and the routing above and below them.
pub(crate) fn measured() -> Classes {
    classes!(class::FORM, class::MEASURED)
}

/// One named setting, restored to `reset` by a double-click anywhere in it.
pub(crate) fn setting(
    l10n: &Phrases,
    label: &str,
    hint: &str,
    control: Html,
    reset: Option<Callback<()>>,
) -> Html {
    let mark = html! { <Help text={l10n.text(hint)} /> };
    setting_with_mark(l10n, label, Some(mark), control, reset)
}

/// [`setting`] for a mark that is not one fixed-key [`Help`] - already-built,
/// a different kind of mark, or none at all.
pub(crate) fn setting_with_mark(
    l10n: &Phrases,
    label: &str,
    mark: Option<Html>,
    control: Html,
    reset: Option<Callback<()>>,
) -> Html {
    field(l10n, label, mark, control, reset, None)
}

/// [`setting`] for an on/off switch, which a narrow form keeps beside its label.
pub(crate) fn switched(
    l10n: &Phrases,
    label: &str,
    hint: &str,
    control: Html,
    reset: Option<Callback<()>>,
) -> Html {
    let mark = html! { <Help text={l10n.text(hint)} /> };
    switched_with_mark(l10n, label, Some(mark), control, reset)
}

/// [`setting_with_mark`] for an on/off switch.
pub(crate) fn switched_with_mark(
    l10n: &Phrases,
    label: &str,
    mark: Option<Html>,
    control: Html,
    reset: Option<Callback<()>>,
) -> Html {
    field(l10n, label, mark, control, reset, Some(class::SWITCH))
}

fn field(
    l10n: &Phrases,
    label: &str,
    mark: Option<Html>,
    control: Html,
    reset: Option<Callback<()>>,
    kind: Option<&'static str>,
) -> Html {
    let (title, ondblclick) = match reset {
        Some(reset) => (
            Some(l10n.text("settings-reset-hint")),
            Some(reset.reform(|event: MouseEvent| event.prevent_default())),
        ),
        None => (None, None),
    };

    html! {
        <div class={classes!(class::FORM_FIELD, kind)} data-test={format!("setting-{label}")} {title} {ondblclick}>
            <label class={class::FORM_LABEL}>
                {l10n.text(label)}
                {mark}
            </label>
            {control}
        </div>
    }
}

/// [`setting`] for a control with no mark beside its label and nothing to
/// restore - a plain label and its control, and no more.
pub(crate) fn unmarked(l10n: &Phrases, label: &str, control: Html) -> Html {
    setting_with_mark(l10n, label, None, control, None)
}

/// A form section's heading: the start of a run of related fields, named once.
/// Always an `<h3>` - the semantically correct element for "a section starts
/// here," and the one every caller should reach for instead of hand-writing a
/// `<span>` or a `<div>` that only `.form-heading`'s styling makes look the
/// same. Never preceded by a rule of its own: `.form-heading` already draws
/// one along its own bottom edge, so a caller after a section break needs
/// nothing before this, and gets nothing doubled if it forgets that.
pub(crate) fn heading(l10n: &Phrases, key: &str, help: Option<Html>) -> Html {
    named_heading(l10n.text(key).into(), help)
}

/// [`heading`] for a caller that also needs a fixed selector to hook a test
/// to, such as `routing_panel`'s `data-test="plugin-routing"` - the one
/// selector every other heading has no use for.
pub(crate) fn heading_with_test(l10n: &Phrases, key: &str, test: &str, help: Option<Html>) -> Html {
    named_heading_with_test(l10n.text(key).into(), test, help)
}

/// [`heading`] for a label that is not one fixed key - a name read from data
/// rather than resolved from it.
pub(crate) fn named_heading(label: AttrValue, help: Option<Html>) -> Html {
    html! {
        <h3 class={class::FORM_HEADING}>
            {label}
            {help}
        </h3>
    }
}

/// [`named_heading`] with a fixed selector to hook a test to.
pub(crate) fn named_heading_with_test(label: AttrValue, test: &str, help: Option<Html>) -> Html {
    html! {
        <h3 class={class::FORM_HEADING} data-test={test.to_string()}>
            {label}
            {help}
        </h3>
    }
}

/// A read-only row: a label and the value beside it. No mark, no reset -
/// there is nothing here to explain or put back.
pub(crate) fn reading(l10n: &Phrases, label: &str, value: Html) -> Html {
    named_reading(l10n.text(label).into(), value)
}

/// [`reading`] with the label already resolved, for a row whose name is not
/// one fixed key.
pub(crate) fn named_reading(label: AttrValue, value: Html) -> Html {
    reading_row(label, value, false)
}

/// [`named_reading`] for the last of a run, which a rule or heading follows
/// and so draws no divider of its own.
pub(crate) fn closing_reading(label: AttrValue, value: Html) -> Html {
    reading_row(label, value, true)
}

fn reading_row(label: AttrValue, value: Html, closing: bool) -> Html {
    html! {
        <div class={classes!(class::FORM_FIELD, class::READING, closing.then_some(class::CLOSING))}>
            <span class={class::FORM_LABEL}>{label}</span>
            {value}
        </div>
    }
}

/// A setting whose answers are a closed set: one button naming the answer, with
/// the rest in the menu it opens.
pub(crate) fn chooser<T>(
    l10n: &Phrases,
    key: &'static str,
    hint: &'static str,
    options: Vec<Choice<T>>,
    current: T,
    on_change: Callback<T>,
    reset: Callback<()>,
) -> Html
where
    T: Copy + PartialEq + 'static,
{
    chooser_with(l10n, key, hint, options, current, on_change, reset, None)
}

/// [`chooser`] for a set that is only *nearly* closed, which gets a field under
/// its answers.
#[expect(clippy::too_many_arguments, reason = "a form row is what it holds")]
pub(crate) fn chooser_with<T>(
    l10n: &Phrases,
    key: &'static str,
    hint: &'static str,
    options: Vec<Choice<T>>,
    current: T,
    on_change: Callback<T>,
    reset: Callback<()>,
    custom: Option<Number<T>>,
) -> Html
where
    T: Copy + PartialEq + 'static,
{
    let control = html! {
        <Select<T>
            {current}
            {options}
            prompt={l10n.text(key)}
            help={l10n.text(hint)}
            test={key}
            onchange={on_change}
            {custom}
        />
    };

    setting(l10n, key, hint, control, Some(reset))
}
