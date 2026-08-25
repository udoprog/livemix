//! A clock a component holds, and the one rule that goes with polling on it.
//!
//! **livemix pushes almost everything**, so a panel that has to *ask* is rare
//! and worth having one shape for. The log window is the first — see
//! `api::LogsRequest` for why a log that pushed itself could feed itself — and
//! what it needed was two things that are easy to get subtly wrong: an interval
//! whose closure outlives the call that made it and is cleared when the
//! component goes, and a guard so a slow answer does not leave two asks in
//! flight carrying the same "since here".
//!
//! Neither is hard; both are the kind of thing a second caller writes *almost*
//! the same. So they are one type, and the shape is stated once.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use yew::prelude::*;

/// An interval that fires a message at a component until it is dropped.
pub(crate) struct Ticker {
    /// Held because dropping the closure is how the browser stops calling it.
    _tick: Closure<dyn FnMut()>,
    /// What to tell the browser to stop, or `None` where there was no window to
    /// ask — which is not an error worth refusing to render over: what it costs
    /// is a panel that does not refresh itself, in a context that has no clock
    /// to refresh it on.
    handle: Option<(web_sys::Window, i32)>,
    /// Whether an ask is out.
    ///
    /// **One at a time.** Every poll carries how far the caller has already got,
    /// so two in flight would both carry the position from before either
    /// answered — and the second's reply would repeat what the first's already
    /// delivered.
    asking: bool,
}

impl Ticker {
    /// Start a clock that sends `msg()` every `every` milliseconds.
    ///
    /// The first tick is the interval away; a caller that wants an answer before
    /// then sends the message itself, which is what opening a panel does.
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
    ///
    /// The caller asks when this says yes and does nothing when it says no, so
    /// the guard is claimed and released in one place rather than being a `bool`
    /// every polling panel remembers to set both ways.
    pub(crate) fn claim(&mut self) -> bool {
        if self.asking {
            return false;
        }

        self.asking = true;
        true
    }

    /// Give the turn back: an answer arrived, or the connection it was asked
    /// over has gone.
    ///
    /// **Both, and the second is not optional.** A request queued on a socket
    /// that then closes is never answered — the queue goes with the connection —
    /// so a panel that only released on an answer would go quiet for the life of
    /// the page after one reconnect.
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
