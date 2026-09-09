//! The window behind a mixer: what it is called, and what colour it is drawn
//! in. The mixer window itself draws only filters; this is where its settings
//! are configured.

use yew::prelude::*;

use crate::components::{ColorSelect, MixConfig, MixView, MixViewId, TextInput, form};
use crate::ctx::link_ctx;
use crate::l10n::L10n;

pub(crate) enum Msg {
    SetView(MixView),
    SetL10n(L10n),
    SetName(String),
    ResetName,
    SetColor(api::Style),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) view: MixViewId,
}

pub(crate) struct MixSettings {
    view: MixView,
    _view_handle: Option<ContextHandle<MixView>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
}

impl Component for MixSettings {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (view, _view_handle) = link_ctx(link, link.callback(Msg::SetView));
        let (l10n, _l10n_handle) = link_ctx::<Self, L10n>(link, link.callback(Msg::SetL10n));

        Self {
            view,
            _view_handle,
            l10n,
            _l10n_handle,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let id = ctx.props().view;

        match msg {
            Msg::SetView(view) => {
                self.view = view;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetName(name) => {
                self.view.set_config(
                    id,
                    MixConfig {
                        name,
                        ..self.view.config(id)
                    },
                );
                false
            }
            Msg::ResetName => {
                self.view.set_config(
                    id,
                    MixConfig {
                        name: String::new(),
                        ..self.view.config(id)
                    },
                );
                false
            }
            Msg::SetColor(style) => {
                self.view.set_color(id, style.color);
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let id = ctx.props().view;

        if !self.view.exists(id) {
            return Html::default();
        }

        let config = self.view.config(id);
        let link = ctx.link();

        html! {
            <div class="form">
                {form::setting(
                    &self.l10n,
                    "config-name",
                    "mix-name-hint",
                    html! {
                        <TextInput
                            test="mix-name"
                            placeholder={self.view.name_of(id, &self.l10n)}
                            value={config.name.clone()}
                            reset_title={self.l10n.text("mix-name-reset")}
                            onreset={link.callback(|()| Msg::ResetName)}
                            oninput={link.callback(Msg::SetName)} />
                    },
                    None,
                )}

                {form::setting(
                    &self.l10n,
                    "config-colour",
                    "mix-color",
                    html! {
                        <ColorSelect
                            style={api::Style::new(self.view.chosen_color(id), api::Color::EMPTY)}
                            auto={api::Style::new(self.view.color_of(id), api::Color::EMPTY)}
                            text=false
                            title={self.l10n.text("mix-color")}
                            onchange={link.callback(Msg::SetColor)} />
                    },
                    None,
                )}
            </div>
        }
    }
}
