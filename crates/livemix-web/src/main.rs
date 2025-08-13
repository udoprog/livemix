mod components;
use self::components::Slider;

mod gain;

use yew::prelude::*;

enum Msg {}

struct App {}

impl Component for App {
    type Message = Msg;
    type Properties = ();

    fn create(_: &Context<Self>) -> Self {
        Self {}
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {}
    }

    fn view(&self, _: &Context<Self>) -> Html {
        html! {
            <div class="container">
                <div class="rows rows-container rows-gap">
                    <h1>{"LiveMix Web"}</h1>

                    <div class="columns columns-container columns-sgap columns-push columns-end">
                        <Slider />
                        <Slider />
                        <Slider />
                        <Slider />
                        <Slider />
                        <Slider />
                        <Slider />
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
