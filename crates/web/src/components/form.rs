//! What a settings row *is*, said once.

use yew::prelude::*;

use crate::components::{Choice, Select};
use crate::l10n::L10n;
use crate::ui::Help;

/// One named setting, restored to `reset` by a double-click anywhere in it.
pub(crate) fn setting(
    l10n: &L10n,
    label: &str,
    hint: &str,
    control: Html,
    reset: Option<Callback<()>>,
) -> Html {
    let (title, ondblclick) = match reset {
        Some(reset) => (
            Some(l10n.text("settings-reset-hint")),
            Some(reset.reform(|event: MouseEvent| event.prevent_default())),
        ),
        None => (None, None),
    };

    html! {
        // Named by its own message key, which is what the row *is* — the same
        // naming `settings-tab-{name}` already uses, and the only thing on a
        // settings row that does not change with the language it is read in.
        // Prefixed, because a row and the one control in it are two elements:
        // several controls already carry their setting's name, and a row
        // answering to it as well is one selector matching both.
        <div class="form-field" data-test={format!("setting-{label}")} {title} {ondblclick}>
            <label class="form-label">
                {l10n.text(label)}
                <Help text={l10n.text(hint)} />
            </label>
            {control}
        </div>
    }
}

/// A setting whose answers are a closed set: one button naming the answer, with
/// the rest in the menu it opens.
pub(crate) fn chooser<T>(
    l10n: &L10n,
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
    l10n: &L10n,
    key: &'static str,
    hint: &'static str,
    options: Vec<Choice<T>>,
    current: T,
    on_change: Callback<T>,
    reset: Callback<()>,
    extra: Option<Callback<Callback<()>, Html>>,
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
            {extra}
        />
    };

    setting(l10n, key, hint, control, Some(reset))
}
