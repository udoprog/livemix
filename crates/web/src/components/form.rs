//! What a settings row *is*, said once.
//!
//! A named setting is a label, the explanation behind the mark beside it, one
//! control, and a double-click that puts it back. That shape lived as private
//! methods on [`crate::components::Settings`], which was right for as long as
//! the settings window was the only place settings were set — and stopped being
//! right the moment the same rows had to appear beside the thing they configure
//! (see [`crate::components::AnalyzerSettings`]).
//!
//! **A second surface imitating this shape is how two surfaces come to disagree
//! about what a setting looks like**, which is `Select`'s own argument for
//! existing one level down. So the rows are free functions over an [`L10n`], the
//! settings window calls them through thin methods that keep their old names,
//! and anything else that has settings to draw calls them directly.

use yew::prelude::*;

use crate::components::{Choice, Select};
use crate::l10n::L10n;
use crate::ui::Help;

/// One named setting, restored to `reset` by a double-click anywhere in it.
///
/// The same gesture a rotary knob and a plugin parameter already answer to
/// (`components/rotary.rs`, `components/plugins.rs`), which is the whole reason
/// it is here: a setting that could not be put back the way every other control
/// in the application is put back is the odd one out, not a deliberate
/// exception.
///
/// It is safe on the toggle groups these pages are mostly made of because
/// picking an option is *stating* it rather than cycling: the two clicks on the
/// way to the double-click set the same option twice, and the reset then lands
/// on top. A control that cycled would be two steps along before the reset
/// arrived, which is why the plugin rows that cycle deliberately do not have
/// this.
///
/// `reset` of `None` is a setting with no default to be put back: a reading, a
/// list of what is set elsewhere, or an action.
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
///
/// One implementation with a thin forwarder rather than two helpers a prop
/// apart: a near-copy is how two rows of one form come to disagree about what a
/// choice looks like, which is `Select`'s own argument for existing.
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
