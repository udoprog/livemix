mod app;
mod colours;
mod components;
mod ctx;
mod e2e;
mod error;
mod file_io;
mod gain;
mod help;
mod knob;
mod l10n;
#[cfg(test)]
mod panic_ban;
mod param;
mod query;
mod session;
mod state;
mod stored;
mod test_ids;
mod theme;
mod toolbar;
mod travel;
mod ui;
mod wheel;

use tracing::Level;
use tracing_subscriber::{Registry, layer::SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};

use crate::app::App;

pub(crate) use self::state::{Fader, Global, GlobalSamples, Port};

#[allow(
    dead_code,
    reason = "a class written in a string of several, or built at runtime, leaves its constant unused"
)]
mod class {
    include!(concat!(env!("OUT_DIR"), "/classes.rs"));
}

const STYLESHEET: &str = include_str!(concat!(env!("OUT_DIR"), "/style.css"));

fn main() {
    console_error_panic_hook::set_once();

    let mut config = WASMLayerConfigBuilder::new();
    config.set_max_level(Level::INFO);

    // Exempt from the panic ban: this runs once, before `App` mounts anything,
    // so there is no live signal or in-progress gesture to lose - the failure
    // this reports (a global subscriber already installed) means `main` ran
    // more than once, which nothing past this line could render correctly
    // anyway.
    if let Err(error) = tracing::subscriber::set_global_default(
        Registry::default().with(WASMLayer::new(config.build())),
    ) {
        panic!("Failed to set logger: {error:?}");
    }

    tracing::info!("Started up");
    yew::Renderer::<App>::new().render();
}
