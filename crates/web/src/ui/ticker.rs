//! A clock a component holds, and the one rule that goes with polling on it.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use yew::prelude::*;

/// An interval that fires a message at a component until it is dropped.
pub(crate) struct Ticker {
    _tick: Closure<dyn FnMut()>,
    handle: Option<(web_sys::Window, i32)>,
    asking: bool,
}

impl Ticker {
    /// Start a clock that sends `msg()` every `every` milliseconds.
    pub(crate) fn every<C, F>(ctx: &Context<C>, every: i32, msg: F) -> Self
    where
        C: Component,
        F: Fn() -> C::Message + 'static,
    {
        let link = ctx.link().clone();
        let _tick = Closure::<dyn FnMut()>::new(move || link.send_message(msg()));

        let handle = web_sys::window().and_then(|window| {
            window
                .set_interval_with_callback_and_timeout_and_arguments_0(
                    _tick.as_ref().unchecked_ref(),
                    every,
                )
                .ok()
                .map(|id| (window, id))
        });

        Self {
            _tick,
            handle,
            asking: false,
        }
    }

    /// Take the turn, or answer `false` where one is already out.
    pub(crate) fn claim(&mut self) -> bool {
        if self.asking {
            return false;
        }

        self.asking = true;
        true
    }

    /// Give the turn back: an answer arrived, or the connection it was asked
    /// over has gone.
    pub(crate) fn release(&mut self) {
        self.asking = false;
    }

    /// Stop the clock. A component calls this from `destroy`; nothing else has
    /// to, since the closure goes when this does.
    pub(crate) fn stop(&mut self) {
        if let Some((window, id)) = self.handle.take() {
            window.clear_interval_with_handle(id);
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Milliseconds on the browser's monotonic clock, for measuring how long
/// something has been waiting rather than how many unrelated messages have
/// gone by meanwhile. Zero outside a real page -- there is no clock to read
/// in a unit test, and nothing there measures elapsed time against it either.
pub(crate) fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|performance| performance.now())
        .unwrap_or(0.0)
}
