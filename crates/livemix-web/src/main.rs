mod components;
use self::components::Slider;

mod gain;

use musli_web::yew021::{self as ws, Connect};
use yew::prelude::*;

enum Msg {
    WebSocket(ws::Msg),
    WebSocketError(ws::Error),
    ConnectionUpdate(ws::State),
    SetVolume(usize, f32),
    OnSetVolume(ws::Packet<api::SetVolume>),
    StateUpdate(ws::Packet<api::State>),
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

struct SliderState {
    volume: f32,
}

struct App {
    service: ws::Service<Self>,
    handle: ws::Handle,
    set_volume: ws::Request<api::SetVolume>,
    sliders: Vec<SliderState>,
    _state: ws::Listener<api::State>,
    _updates: ws::StateListener,
    open: bool,
    ready: bool,
}

impl Component for App {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let (mut service, handle) = ws::Service::new(ctx, Connect::location_with_path("/ws"));

        service.connect();

        let _state = handle.listen(ctx, Msg::StateUpdate);
        let _updates = handle.state_changes(ctx, Msg::ConnectionUpdate);

        Self {
            service,
            handle,
            set_volume: ws::Request::empty(),
            sliders: vec![SliderState { volume: 0.0 }],
            _state,
            _updates,
            open: false,
            ready: false,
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
            Msg::ConnectionUpdate(state) => {
                self.open = matches!(state, ws::State::Open);

                if matches!(state, ws::State::Closed) {
                    self.ready = false;
                }

                true
            }
            Msg::SetVolume(port, volume) => {
                let req = api::SetVolumeRequest {
                    port_id: port as u32,
                    volume,
                };

                self.set_volume = self.handle.request(ctx, req, Msg::OnSetVolume);

                if let Some(slider) = self.sliders.get_mut(port) {
                    slider.volume = volume;
                }

                false
            }
            Msg::OnSetVolume(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                false
            }
            Msg::StateUpdate(packet) => {
                let Some(state) = packet.decode_broadcast(ctx) else {
                    return false;
                };

                match state {
                    api::StateBody::Started => {
                        self.ready = true;
                        return true;
                    }
                    api::StateBody::SetVolume(api::SetVolumeRequest { port_id, volume }) => {
                        if let Some(slider) = self.sliders.get_mut(port_id as usize) {
                            slider.volume = volume;
                            return true;
                        }
                    }
                }

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let started = if self.ready { "Ready" } else { "Not ready" };

        let status = if self.open {
            html! { <p class="success">{format!("Connected / {started}")}</p> }
        } else {
            html! { <p class="danger">{format!("Disconnected / {started}")}</p> }
        };

        html! {
            <div class="container">
                <div class="rows rows-container rows-gap">
                    <h1>{"LiveMix Web"}</h1>

                    {status}

                    <div class="columns columns-container columns-sgap columns-push columns-end">
                        {for self.sliders.iter().enumerate().map(|(index, s)| {
                            let onvolume = ctx.link().callback(move |v: f32| Msg::SetVolume(index, v));
                            html!(<Slider {onvolume} volume={s.volume} disabled={!self.ready} />)
                        })}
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
