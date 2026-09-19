//! **The Library's activity area**: the one place that says what file work
//! the desk is doing for the Library. Today that is the look through the
//! takes folder for recordings it has no record of; other file work is meant
//! to gather here too, rather than on the row it happens to concern.

use yew::prelude::*;

use crate::Global;
use crate::ctx::link_ctx;
use crate::l10n::{FluentValue, L10n, args};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Told when a look finishes, so the list can be read again with what it
    /// added.
    pub(crate) onfinished: Callback<()>,
}

pub(crate) enum Msg {
    Scan,
    SetL10n(L10n),
    Dismiss,
}

pub(crate) struct LibraryActivity {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    _scan: crate::state::Listener<()>,
    scan: api::LibraryScanEvent,
    /// The look whose result was put away, by the revision it ended on.
    dismissed: Option<u64>,
}

impl Component for LibraryActivity {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        Self {
            _scan: global.on_library_scan(ctx.link().callback(|()| Msg::Scan)),
            scan: global.library_scan(),
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            dismissed: None,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Scan => {
                let next = self.global.library_scan();
                let finished = !next.running && next.revision != self.scan.revision;
                self.scan = next;

                if finished {
                    ctx.props().onfinished.emit(());
                }

                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Dismiss => {
                self.dismissed = Some(self.scan.revision);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let scan = &self.scan;

        if scan.running {
            let line = match scan.total {
                0 => self.l10n.text("library-scan-starting").to_string(),
                total => self.l10n.msg(
                    "library-scan-running",
                    &args([
                        ("checked", FluentValue::from(scan.checked)),
                        ("total", FluentValue::from(total)),
                    ]),
                ),
            };

            return html! {
                <div class="library-activity" data-test="library-activity" role="status">
                    <div class="library-activity-row" data-test="library-scan" data-running="">
                        <icon name="arrow-path" class="library-spinner" aria-hidden="true" />
                        <span>{line}</span>
                    </div>
                </div>
            };
        }

        let finished = scan.revision > 0 && (scan.found > 0 || !scan.skipped.is_empty());

        if !finished || self.dismissed == Some(scan.revision) {
            return html! {};
        }

        let found = (scan.found > 0).then(|| {
            let count = FluentValue::from(scan.found);

            html! {
                <span>{self.l10n.msg("library-scan-found", &args([("count", count)]))}</span>
            }
        });

        let skipped = (!scan.skipped.is_empty()).then(|| {
            let count = FluentValue::from(scan.skipped.len());

            html! {
                <details class="library-activity-skipped" data-test="library-scan-skipped">
                    <summary>{self.l10n.msg("library-scan-skipped", &args([("count", count)]))}</summary>
                    <ul>
                        {for scan.skipped.iter().map(|skipped| {
                            let reason = self.l10n.text(match skipped.problem {
                                api::LibraryScanProblem::Unreadable => "library-scan-unreadable",
                                api::LibraryScanProblem::NotAudio => "library-scan-not-audio",
                            });

                            html! {
                                <li data-test="library-scan-skipped-file">
                                    <span class="library-activity-file">{skipped.file.clone()}</span>
                                    <span class="library-activity-reason">{reason}</span>
                                </li>
                            }
                        })}
                    </ul>
                </details>
            }
        });

        html! {
            <div class="library-activity" data-test="library-activity" role="status">
                <div class="library-activity-row" data-test="library-scan">
                    <icon name="magnifying-glass" aria-hidden="true" />
                    <div class="library-activity-text">
                        {for found}
                        {for skipped}
                    </div>
                    <button
                        type="button"
                        class="btn"
                        data-test="library-activity-dismiss"
                        title={self.l10n.text("library-activity-dismiss")}
                        aria-label={self.l10n.text("library-activity-dismiss")}
                        onclick={ctx.link().callback(|_: MouseEvent| Msg::Dismiss)}
                    >
                        <icon name="x-mark" />
                    </button>
                </div>
            </div>
        }
    }
}
