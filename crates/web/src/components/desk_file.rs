//! Exporting the desk to a file, and importing one, each in a dialog of its
//! own that asks which parts of the desk to take.

use api::{DeskFile, DeskFileError, DeskImportMode, DeskImportRefusal, DeskSection};
use yew::prelude::*;

use crate::components::{Dialog, Switch, form};
use crate::ctx::use_ctx;
use crate::l10n::L10n;
use crate::state::Global;

/// The name a saved desk takes.
const FILE_NAME: &str = "desk.json";

/// The message naming a section, and the one explaining it.
fn words(section: DeskSection) -> (&'static str, &'static str) {
    match section {
        DeskSection::Strips => ("desk-section-strips", "desk-section-strips-hint"),
        DeskSection::Buses => ("desk-section-buses", "desk-section-buses-hint"),
        DeskSection::Plugins => ("desk-section-plugins", "desk-section-plugins-hint"),
        DeskSection::Controllers => ("desk-section-controllers", "desk-section-controllers-hint"),
        DeskSection::Layouts => ("desk-section-layouts", "desk-section-layouts-hint"),
        DeskSection::Settings => ("desk-section-settings", "desk-section-settings-hint"),
    }
}

/// One switch per section offered, each on while it is chosen.
fn switches(
    l10n: &L10n,
    test: &str,
    offered: &[DeskSection],
    chosen: &UseStateHandle<Vec<DeskSection>>,
) -> Html {
    offered
        .iter()
        .map(|&section| {
            let (label, hint) = words(section);
            let on = chosen.contains(&section);

            let onchange = {
                let chosen = chosen.clone();

                Callback::from(move |on: bool| {
                    let mut next = (*chosen).clone();
                    next.retain(|&held| held != section);

                    if on {
                        next.push(section);
                    }

                    chosen.set(next);
                })
            };

            let control = html! {
                <Switch {on} {onchange} test={format!("{test}-{}", section.short())} />
            };

            form::setting(l10n, label, hint, control, None)
        })
        .collect()
}

/// The error card standing in place of a dialog's form, with the one thing to
/// do about it.
fn error_card(
    test: &str,
    message: AttrValue,
    action: AttrValue,
    onclick: Callback<MouseEvent>,
) -> Html {
    html! {
        <div class="error-card desk-file-error" role="alert" data-test={format!("{test}-error")}>
            <icon name="exclamation-triangle" class="error-card-icon" aria-hidden="true" />
            <span class="error-card-text" title={message.clone()}>{message}</span>
            <button
                type="button"
                class="btn error-card-action"
                data-test={format!("{test}-error-action")}
                {onclick}
            >
                {action}
            </button>
        </div>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct ExportProps {
    pub(crate) on_close: Callback<()>,
}

/// Where an export stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Exporting {
    Choosing,
    Waiting,
    Failed,
}

/// **Export the desk**: a switch for each part of it, all on, and the press
/// that saves the chosen parts as `desk.json`.
#[function_component]
pub(crate) fn ExportDesk(props: &ExportProps) -> Html {
    let l10n = use_ctx::<L10n>();
    let global = use_ctx::<Global>();
    let chosen = use_state(|| DeskSection::ALL.to_vec());
    let stage = use_state_eq(|| Exporting::Choosing);

    let export = {
        let chosen = chosen.clone();
        let stage = stage.clone();
        let on_close = props.on_close.clone();

        Callback::from(move |_: MouseEvent| {
            let sections = DeskSection::ALL
                .into_iter()
                .filter(|section| chosen.contains(section))
                .collect::<Vec<_>>();

            if sections.is_empty() {
                return;
            }

            stage.set(Exporting::Waiting);

            let stage = stage.clone();
            let on_close = on_close.clone();

            global.export_desk(
                sections,
                Callback::from(move |json: Option<String>| match json {
                    Some(json) => {
                        let _ = crate::file_io::download_text(FILE_NAME, "application/json", &json);
                        on_close.emit(());
                    }
                    None => stage.set(Exporting::Failed),
                }),
            );
        })
    };

    let body = if *stage == Exporting::Failed {
        let retry = {
            let stage = stage.clone();
            Callback::from(move |_: MouseEvent| stage.set(Exporting::Choosing))
        };

        error_card(
            "desk-export",
            l10n.text("desk-export-failed"),
            l10n.text("desk-try-again"),
            retry,
        )
    } else {
        let waiting = *stage == Exporting::Waiting;
        let disabled = waiting || chosen.is_empty();

        html! {
            <>
                <div class={classes!(form::class(false), "desk-file-form")}>
                    <span class="form-hint">{l10n.text("desk-export-lead")}</span>
                    {switches(&l10n, "desk-export", &DeskSection::ALL, &chosen)}
                </div>
                <footer class="desk-file-footer">
                    <button
                        type="button"
                        class={classes!("btn", "desk-file-go", disabled.then_some("disabled"))}
                        data-test="desk-export-save"
                        title={l10n.text("desk-export-save-hint")}
                        {disabled}
                        onclick={export}
                    >
                        <icon name="arrow-down-tray" aria-hidden="true" />
                        <span>{l10n.text("desk-export-save")}</span>
                    </button>
                </footer>
            </>
        }
    };

    html! {
        <Dialog
            test="desk-export"
            icon="arrow-up-tray"
            title={l10n.text("desk-export-title")}
            class="desk-file-panel"
            on_close={props.on_close.clone()}
        >
            {body}
        </Dialog>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct ImportProps {
    /// What the chosen file holds, or `None` where it could not be read.
    pub(crate) text: Option<AttrValue>,
    /// Choose another file instead.
    pub(crate) on_again: Callback<()>,
    pub(crate) on_close: Callback<()>,
}

/// The message a refused file is refused with.
fn refusal(refusal: DeskImportRefusal) -> &'static str {
    match refusal {
        DeskImportRefusal::Malformed => "desk-import-malformed",
        DeskImportRefusal::Newer => "desk-import-newer",
    }
}

/// **Import a desk file**: the parts it holds, each a switch, and whether to
/// add them beside what the desk has or replace the desk's with them. A file
/// that is not a desk this livemix can read is an error card instead.
#[function_component]
pub(crate) fn ImportDesk(props: &ImportProps) -> Html {
    let l10n = use_ctx::<L10n>();
    let global = use_ctx::<Global>();

    let read = use_memo(props.text.clone(), |text| match text {
        Some(text) => DeskFile::from_json(text),
        None => Err(DeskFileError::Malformed),
    });

    let held = match &*read {
        Ok(file) => file.sections(),
        Err(_) => Vec::new(),
    };

    let chosen = use_state(|| held.clone());
    let waiting = use_state_eq(|| false);
    let refused = use_state_eq(|| None::<DeskImportRefusal>);

    let refused_now = match &*read {
        Err(error) => Some(DeskImportRefusal::from(*error)),
        Ok(_) => *refused,
    };

    let body = if let Some(why) = refused_now {
        let again = {
            let on_again = props.on_again.clone();
            Callback::from(move |_: MouseEvent| on_again.emit(()))
        };

        error_card(
            "desk-import",
            l10n.text(refusal(why)),
            l10n.text("desk-import-again"),
            again,
        )
    } else if held.is_empty() {
        html! {
            <p class="empty-note desk-file-empty" data-test="desk-import-empty">
                {l10n.text("desk-import-empty")}
            </p>
        }
    } else {
        let import = |mode: DeskImportMode| {
            let chosen = chosen.clone();
            let waiting = waiting.clone();
            let refused = refused.clone();
            let global = global.clone();
            let text = props.text.clone().unwrap_or_default();
            let on_close = props.on_close.clone();

            Callback::from(move |_: MouseEvent| {
                let sections = DeskSection::ALL
                    .into_iter()
                    .filter(|section| chosen.contains(section))
                    .collect::<Vec<_>>();

                if sections.is_empty() {
                    return;
                }

                waiting.set(true);

                let waiting = waiting.clone();
                let refused = refused.clone();
                let on_close = on_close.clone();

                global.import_desk(
                    text.to_string(),
                    sections,
                    mode,
                    Callback::from(move |why: Option<DeskImportRefusal>| match why {
                        None => on_close.emit(()),
                        Some(why) => {
                            waiting.set(false);
                            refused.set(Some(why));
                        }
                    }),
                );
            })
        };

        let disabled = *waiting || chosen.is_empty();

        html! {
            <>
                <div class={classes!(form::class(false), "desk-file-form")}>
                    <span class="form-hint">{l10n.text("desk-import-lead")}</span>
                    {switches(&l10n, "desk-import", &held, &chosen)}
                </div>
                <footer class="desk-file-footer">
                    <button
                        type="button"
                        class={classes!("btn", "desk-file-replace", disabled.then_some("disabled"))}
                        data-test="desk-import-replace"
                        title={l10n.text("desk-import-replace-hint")}
                        {disabled}
                        onclick={import(DeskImportMode::Replace)}
                    >
                        <icon name="arrow-path" aria-hidden="true" />
                        <span>{l10n.text("desk-import-replace")}</span>
                    </button>
                    <button
                        type="button"
                        class={classes!("btn", "desk-file-go", disabled.then_some("disabled"))}
                        data-test="desk-import-add"
                        title={l10n.text("desk-import-add-hint")}
                        {disabled}
                        onclick={import(DeskImportMode::Add)}
                    >
                        <icon name="plus" aria-hidden="true" />
                        <span>{l10n.text("desk-import-add")}</span>
                    </button>
                </footer>
            </>
        }
    };

    html! {
        <Dialog
            test="desk-import"
            icon="arrow-down-tray"
            title={l10n.text("desk-import-title")}
            class="desk-file-panel"
            on_close={props.on_close.clone()}
        >
            {body}
        </Dialog>
    }
}
