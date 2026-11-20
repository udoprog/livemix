//! Exporting the desk to a file, and importing one, each in a dialog of its
//! own that asks which parts of the desk to take.

use api::{DeskFile, DeskFileError, DeskImportMode, DeskImportRefusal, DeskSection, MixId};
use sockel::{Align, Gap, Justify, cluster};
use yew::prelude::*;

use crate::class;
use crate::components::{Dialog, MixView, Swatch, form};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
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
        DeskSection::Mixers => ("desk-section-mixers", "desk-section-mixers-hint"),
        DeskSection::Settings => ("desk-section-settings", "desk-section-settings-hint"),
    }
}

/// One switch per section offered, each on while it is chosen.
fn switches(
    l10n: &Phrases,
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
                <sockel::Switch {on} on_change={onchange} testid={format!("{test}-{}", section.short())} />
            };

            form::setting(l10n, label, hint, control, None)
        })
        .collect()
}

/// One switch per mixer offered, each on while it is chosen, under the
/// section's own.
fn mixer_switches(
    l10n: &Phrases,
    mix_view: &MixView,
    offered: &[MixId],
    chosen: &UseStateHandle<Vec<MixId>>,
) -> Html {
    offered
        .iter()
        .map(|&id| {
            let name = mix_view.name_of(id, l10n);
            let on = chosen.contains(&id);

            let onchange = {
                let chosen = chosen.clone();

                Callback::from(move |on: bool| {
                    let mut next = (*chosen).clone();
                    next.retain(|&held| held != id);

                    if on {
                        next.push(id);
                    }

                    chosen.set(next);
                })
            };

            html! {
                <div class={class::FORM_FIELD} data-test="desk-export-mixer" data-mixer={id.to_string()}>
                    <label class={classes!(class::FORM_LABEL, class::CONTAIN)}>
                        <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::INDENT)}>
                        <Swatch color={mix_view.color_of(id)} />
                        <span class={class::TRUNCATE} data-test="desk-export-mixer-name">{name}</span>
                        </div>
                    </label>
                    <sockel::Switch {on} on_change={onchange} testid="desk-export-mixer-switch" />
                </div>
            }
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
        <div class={classes!(class::ERROR_CARD, class::DESK_FILE_ERROR)} role="alert" data-test={format!("{test}-error")}>
            <icon name="exclamation-triangle" class={class::ERROR_CARD_ICON} aria-hidden="true" />
            <span class={class::ERROR_CARD_TEXT} title={message.clone()}>{message}</span>
            <button
                type="button"
                class={classes!(sockel::class::BUTTON, class::ERROR_CARD_ACTION)}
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
    /// The mixer this was opened from, which starts as the only mixer chosen.
    #[prop_or_default]
    pub(crate) mixer: Option<MixId>,
    pub(crate) on_close: Callback<()>,
}

/// Where an export stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Exporting {
    Choosing,
    Waiting,
    Failed,
}

/// **Export the desk**: a switch for each part of it, all on, and one for
/// each mixer, and the press that saves the chosen parts as `desk.json`.
/// Opened from a mixer, that mixer is the only one chosen.
#[function_component]
pub(crate) fn ExportDesk(props: &ExportProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let global = use_ctx::<Global>();
    let mix_view = use_ctx::<MixView>();
    let chosen = use_state(|| DeskSection::ALL.to_vec());
    let stage = use_state_eq(|| Exporting::Choosing);

    let mut offered = mix_view.listed();

    if let Some(id) = props.mixer
        && !offered.contains(&id)
    {
        offered.push(id);
    }

    let chosen_mixers = {
        let offered = offered.clone();
        let mixer = props.mixer;
        use_state(move || match mixer {
            Some(id) => vec![id],
            None => offered,
        })
    };

    let export = {
        let chosen = chosen.clone();
        let chosen_mixers = chosen_mixers.clone();
        let offered = offered.clone();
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

            let mixers = offered
                .iter()
                .any(|id| !chosen_mixers.contains(id))
                .then(|| (*chosen_mixers).clone());

            stage.set(Exporting::Waiting);

            let stage = stage.clone();
            let on_close = on_close.clone();

            global.export_desk(
                sections,
                mixers,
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
            l10n.text("desk-export-failed").into(),
            l10n.text("desk-try-again").into(),
            retry,
        )
    } else {
        let waiting = *stage == Exporting::Waiting;
        let disabled = waiting || chosen.is_empty();
        let (before, after) = DeskSection::ALL.split_at(
            DeskSection::ALL
                .iter()
                .position(|&section| section == DeskSection::Mixers)
                .map_or(DeskSection::ALL.len(), |index| index + 1),
        );

        html! {
            <>
                <div class={classes!(form::class(false), class::DESK_FILE_FORM)}>
                    <span class={class::FORM_HINT}>{l10n.text("desk-export-lead")}</span>
                    {switches(&l10n, "desk-export", before, &chosen)}
                    if chosen.contains(&DeskSection::Mixers) {
                        {mixer_switches(&l10n, &mix_view, &offered, &chosen_mixers)}
                    }
                    {switches(&l10n, "desk-export", after, &chosen)}
                </div>
                <div class={classes!(cluster(Gap::Normal, Justify::End, Align::Stretch, false, false), sockel::class::DIALOG_FOOT)} data-test="desk-file-footer">
                    <button
                        type="button"
                        class={classes!(sockel::class::BUTTON, class::DESK_FILE_GO, disabled.then_some(class::DISABLED))}
                        data-test="desk-export-save"
                        title={l10n.text("desk-export-save-hint")}
                        {disabled}
                        onclick={export}
                    >
                        <icon name="arrow-down-tray" aria-hidden="true" />
                        <span>{l10n.text("desk-export-save")}</span>
                    </button>
                </div>
            </>
        }
    };

    html! {
        <Dialog
            test="desk-export"
            icon="arrow-up-tray"
            title={l10n.text("desk-export-title")}
            class={class::DESK_FILE_PANEL}
            on_close={props.on_close.clone()}
        >
            {body}
        </Dialog>
    }
}

/// What stands in the import dialog once the file is taken: that it is, and
/// the presses to undo it or to be done.
fn undo_body(
    l10n: &Phrases,
    global: &Global,
    imported: &UseStateHandle<Option<Imported>>,
    on_close: &Callback<()>,
) -> Html {
    let undo = match &**imported {
        Some(Imported::Done(undo)) => Some(undo.clone()),
        _ => None,
    };

    if let Some(Imported::UndoFailed(undo)) = &**imported {
        let retry = {
            let imported = imported.clone();
            let undo = undo.clone();
            Callback::from(move |_: MouseEvent| {
                imported.set(Some(Imported::Done(undo.clone())));
            })
        };

        return error_card(
            "desk-undo",
            l10n.text("desk-undo-failed").into(),
            l10n.text("desk-try-again").into(),
            retry,
        );
    }

    let onundo = {
        let imported = imported.clone();
        let global = global.clone();
        let on_close = on_close.clone();
        let undo = undo.clone();

        Callback::from(move |_: MouseEvent| {
            let Some(undo) = undo.clone() else {
                return;
            };

            imported.set(Some(Imported::UndoWaiting));

            let imported = imported.clone();
            let on_close = on_close.clone();

            global.import_desk(
                undo.to_string(),
                DeskSection::ALL.to_vec(),
                DeskImportMode::Replace,
                None,
                Callback::from(
                    move |result: Result<String, DeskImportRefusal>| match result {
                        Ok(_) => on_close.emit(()),
                        Err(_) => imported.set(Some(Imported::UndoFailed(undo.clone()))),
                    },
                ),
            );
        })
    };

    let ondone = {
        let on_close = on_close.clone();
        Callback::from(move |_: MouseEvent| on_close.emit(()))
    };

    let disabled = undo.as_ref().is_none_or(|undo| undo.is_empty());

    html! {
        <>
            <div class={classes!(form::class(false), class::DESK_FILE_FORM)}>
                <span class={class::FORM_HINT} data-test="desk-import-done">
                    {l10n.text("desk-import-done")}
                </span>
            </div>
            <div class={classes!(cluster(Gap::Normal, Justify::End, Align::Stretch, false, false), sockel::class::DIALOG_FOOT)} data-test="desk-file-footer">
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, class::DESK_FILE_UNDO, disabled.then_some(class::DISABLED))}
                    data-test="desk-import-undo"
                    title={l10n.text("desk-import-undo-hint")}
                    {disabled}
                    onclick={onundo}
                >
                    <icon name="arrow-uturn-left" aria-hidden="true" />
                    <span>{l10n.text("desk-import-undo")}</span>
                </button>
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, class::DESK_FILE_GO)}
                    data-test="desk-import-finish"
                    onclick={ondone}
                >
                    <icon name="check" aria-hidden="true" />
                    <span>{l10n.text("desk-import-finish")}</span>
                </button>
            </div>
        </>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct ImportProps {
    /// What the chosen file holds, or `None` where it could not be read.
    pub(crate) text: Option<AttrValue>,
    /// The mixer this was opened from, which a file of one mixer replaces.
    #[prop_or_default]
    pub(crate) mixer: Option<MixId>,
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

/// Where an import stands once the file is taken.
#[derive(Clone, PartialEq)]
enum Imported {
    /// Taken, with the desk file that puts back the desk as it was before.
    Done(AttrValue),
    UndoWaiting,
    UndoFailed(AttrValue),
}

/// **Import a desk file**: the parts it holds, each a switch, and whether to
/// add them beside what the desk has or replace the desk's with them. A file
/// that is not a desk this livemix can read is an error card instead. Once
/// taken, Undo puts back the whole desk as it stood just before.
///
/// Opened from a mixer, replacing is the main press, and a file of one mixer
/// replaces that mixer rather than the one it was saved from.
#[function_component]
pub(crate) fn ImportDesk(props: &ImportProps) -> Html {
    let l10n = use_ctx::<Phrases>();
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
    let imported = use_state_eq(|| None::<Imported>);

    let refused_now = match &*read {
        Err(error) => Some(DeskImportRefusal::from(*error)),
        Ok(_) => *refused,
    };

    let body = if imported.is_some() {
        undo_body(&l10n, &global, &imported, &props.on_close)
    } else if let Some(why) = refused_now {
        let again = {
            let on_again = props.on_again.clone();
            Callback::from(move |_: MouseEvent| on_again.emit(()))
        };

        error_card(
            "desk-import",
            l10n.text(refusal(why)).into(),
            l10n.text("desk-import-again").into(),
            again,
        )
    } else if held.is_empty() {
        html! {
            <p class={classes!(class::EMPTY_NOTE, class::DESK_FILE_EMPTY)} data-test="desk-import-empty">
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
            let imported = imported.clone();
            let into = props.mixer;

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
                let imported = imported.clone();

                global.import_desk(
                    text.to_string(),
                    sections,
                    mode,
                    into,
                    Callback::from(move |result: Result<String, DeskImportRefusal>| {
                        waiting.set(false);

                        match result {
                            Ok(undo) => imported.set(Some(Imported::Done(undo.into()))),
                            Err(why) => refused.set(Some(why)),
                        }
                    }),
                );
            })
        };

        let disabled = *waiting || chosen.is_empty();
        let from_mixer = props.mixer.is_some();

        let replace = html! {
            <button
                type="button"
                class={classes!(
                    sockel::class::BUTTON,
                    if from_mixer { class::DESK_FILE_GO } else { class::DESK_FILE_REPLACE },
                    disabled.then_some(class::DISABLED),
                )}
                data-test="desk-import-replace"
                title={l10n.text(if from_mixer {
                    "mix-import-replace-hint"
                } else {
                    "desk-import-replace-hint"
                })}
                {disabled}
                onclick={import(DeskImportMode::Replace)}
            >
                <icon name="arrow-path" aria-hidden="true" />
                <span>{l10n.text("desk-import-replace")}</span>
            </button>
        };

        let add = html! {
            <button
                type="button"
                class={classes!(
                    sockel::class::BUTTON,
                    if from_mixer { class::DESK_FILE_ADD } else { class::DESK_FILE_GO },
                    disabled.then_some(class::DISABLED),
                )}
                data-test="desk-import-add"
                title={l10n.text("desk-import-add-hint")}
                {disabled}
                onclick={import(DeskImportMode::Add)}
            >
                <icon name="plus" aria-hidden="true" />
                <span>{l10n.text("desk-import-add")}</span>
            </button>
        };

        let (first, last) = if from_mixer {
            (add, replace)
        } else {
            (replace, add)
        };

        html! {
            <>
                <div class={classes!(form::class(false), class::DESK_FILE_FORM)}>
                    <span class={class::FORM_HINT}>{l10n.text("desk-import-lead")}</span>
                    {switches(&l10n, "desk-import", &held, &chosen)}
                </div>
                <div class={classes!(cluster(Gap::Normal, Justify::End, Align::Stretch, false, false), sockel::class::DIALOG_FOOT)} data-test="desk-file-footer">
                    {first}
                    {last}
                </div>
            </>
        }
    };

    html! {
        <Dialog
            test="desk-import"
            icon="arrow-down-tray"
            title={l10n.text("desk-import-title")}
            class={class::DESK_FILE_PANEL}
            on_close={props.on_close.clone()}
        >
            {body}
        </Dialog>
    }
}
