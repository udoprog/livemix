mod components;
use self::components::Slider;

mod gain;

use musli_web::yew021::{self as ws, Connect};
use yew::prelude::*;

enum Msg {
    WebSocket(ws::Msg),
    WebSocketError(ws::Error),
    SetVolume(u32, f32),
    OnSetVolume(ws::Packet<api::SetVolume>),
}

impl From<ws::Msg> for Msg {
    #[inline]
    fn from(msg: ws::Msg) -> Self {
        Msg::WebSocket(msg)
    }
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(error: ws::Error) -> Self {
        Msg::WebSocketError(error)
    }
}

struct App {
    service: ws::Service<Self>,
    handle: ws::Handle,
    set_volume: ws::Request<api::SetVolume>,
}

impl Component for App {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let (mut service, handle) = ws::Service::new(ctx, Connect::location_with_path("/ws"));

        service.connect();

        Self {
            service,
            handle,
            set_volume: ws::Request::empty(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocket(msg) => {
                self.service.update(msg);
                false
            }
            Msg::WebSocketError(error) => {
                log::error!("WebSocket error: {error}");
                false
            }
            Msg::SetVolume(port, volume) => {
                log::info!("set volume {volume}");

                let req = api::SetVolumeRequest {
                    port_id: port,
                    volume,
                };

                self.set_volume = self.handle.request(ctx, req, Msg::OnSetVolume);
                false
            }
            Msg::OnSetVolume(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let onvolume = ctx.link().callback(|v| Msg::SetVolume(0, v));

        html! {
            <div class="container">
                <div class="rows rows-container rows-gap">
                    <h1>{"LiveMix Web"}</h1>

                    <div class="columns columns-container columns-sgap columns-push columns-end">
                        <Slider {onvolume} />
                    </div>
                </div>
            </div>
        }
    }
}

fn main() {
    wasm_logger::init(wasm_logger::Config::default());
    log::trace!("Started up");
    yew::Renderer::<App>::new().render();
}
