//! Watching how wide one element actually is.
//!
//! A window with a rail of tabs down its side needs the rail on top once it is
//! too narrow to read a page beside one, and how narrow that is depends on the
//! window rather than on the screen: the same settings window is wide in the
//! centre dock and narrow at the side.
//!
//! That is what CSS container queries are for, and they cannot be used here.
//! `container-type` implies `contain: layout`, which makes the element a
//! containing block for `position: fixed` descendants, and these windows hold
//! several, since every menu in the app is fixed and placed from viewport
//! coordinates. Declaring a container would put the clock's buffer-size menu
//! somewhere else on the screen entirely. A query also cannot restyle the
//! container itself, which is the element whose columns have to change.
//!
//! So the measurement is taken explicitly and handed back as a bool.

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use web_sys::{Element, ResizeObserver};
use yew::prelude::*;

/// A [`ResizeObserver`] on one element, reporting whether it is narrower than a
/// threshold.
///
/// Held for as long as the component is on screen; dropping it detaches the
/// callback the browser is holding.
pub(crate) struct WidthWatch {
    observer: Option<ResizeObserver>,
    /// Held only so it outlives the registration.
    _callback: Option<Closure<dyn FnMut()>>,
}

impl WidthWatch {
    pub(crate) const fn new() -> Self {
        Self {
            observer: None,
            _callback: None,
        }
    }

    /// Start watching `node`, or keep watching it.
    ///
    /// Safe to call from every `rendered`: observing the same element twice is
    /// idempotent, and the element only exists once there is something to
    /// measure.
    pub(crate) fn observe(&mut self, node: &NodeRef, narrow_below: f64, on_narrow: Callback<bool>) {
        self.measure(
            node,
            Callback::from(move |width: f64| on_narrow.emit(width < narrow_below)),
        );
    }

    /// The same, reporting how wide it is rather than whether it is narrow.
    ///
    /// What a caller needs when the answer is a *number* of things rather than
    /// a layout: how many readings fit along a ruler, say, where there is no one
    /// threshold and a bool would have to become a list of them.
    pub(crate) fn measure(&mut self, node: &NodeRef, on_width: Callback<f64>) {
        if self.observer.is_none() {
            let node = node.clone();

            let callback = Closure::<dyn FnMut()>::new(move || {
                let Some(element) = node.cast::<Element>() else {
                    return;
                };

                let width = element.get_bounding_client_rect().width();

                // A width of zero is an element that is not being drawn: a
                // window put away, a page not on show. Answering it would report
                // every window as narrow the moment it is hidden.
                if width <= 0.0 {
                    return;
                }

                on_width.emit(width);
            });

            self.observer = Some(
                ResizeObserver::new(callback.as_ref().unchecked_ref()).expect_throw("width watch"),
            );
            self._callback = Some(callback);
        }

        if let (Some(observer), Some(element)) = (self.observer.as_ref(), node.cast::<Element>()) {
            observer.observe(&element);
        }
    }

    pub(crate) fn disconnect(&mut self) {
        if let Some(observer) = self.observer.take() {
            observer.disconnect();
        }
    }
}
