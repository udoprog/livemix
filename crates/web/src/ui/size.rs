//! Watching how big one element actually is.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::Array;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use web_sys::{Element, ResizeObserver, ResizeObserverEntry, ResizeObserverSize};
use yew::prelude::*;

/// A [`ResizeObserver`] on one element, reporting what it measures.
pub(crate) struct SizeWatch {
    observer: Option<ResizeObserver>,
    observed: Option<Element>,
    _callback: Option<Closure<dyn FnMut(Array)>>,
    pending: Rc<Cell<Option<(f64, f64)>>>,
    frame: Rc<Cell<Option<i32>>>,
    _frame_callback: Option<Closure<dyn FnMut()>>,
}

/// **The watch ends with the thing that owns it, without anybody remembering.**
impl Drop for SizeWatch {
    fn drop(&mut self) {
        // Before the fields go, so the observer is detached while the closure it
        // would call is still alive to be called.
        self.disconnect();
    }
}

impl SizeWatch {
    pub(crate) fn new() -> Self {
        Self {
            observer: None,
            observed: None,
            _callback: None,
            pending: Rc::new(Cell::new(None)),
            frame: Rc::new(Cell::new(None)),
            _frame_callback: None,
        }
    }

    /// Start watching `node`, or keep watching it, reporting whether it is
    /// narrower than a threshold.
    pub(crate) fn observe(&mut self, node: &NodeRef, narrow_below: f64, on_narrow: Callback<bool>) {
        self.measure(
            node,
            Callback::from(move |width: f64| on_narrow.emit(width < narrow_below)),
        );
    }

    /// The same, reporting how wide it is rather than whether it is narrow.
    pub(crate) fn measure(&mut self, node: &NodeRef, on_width: Callback<f64>) {
        self.watch(
            node,
            Callback::from(move |(width, _): (f64, f64)| on_width.emit(width)),
        );
    }

    /// Both axes, for a control that is laid out against each of them.
    pub(crate) fn watch(&mut self, node: &NodeRef, on_size: Callback<(f64, f64)>) {
        if self.observer.is_none() {
            // The frame that reports what was measured. Made first, because the
            // observer's own callback is what asks for it.
            let waiting = self.pending.clone();
            let asked = self.frame.clone();

            let frame_callback = Closure::<dyn FnMut()>::new(move || {
                asked.set(None);

                if let Some((width, height)) = waiting.take() {
                    on_size.emit((width, height));
                }
            });

            let waiting = self.pending.clone();
            let asked = self.frame.clone();
            let deferred = frame_callback.as_ref().clone();

            let callback = Closure::<dyn FnMut(Array)>::new(move |entries: Array| {
                let Some(entry) = entries.iter().next_back() else {
                    return;
                };

                let entry = entry.unchecked_into::<ResizeObserverEntry>();
                let Some((width, height)) = border_box(&entry) else {
                    return;
                };

                // A size of zero is an element that is not being drawn: a window
                // put away, a page not on show. Answering it would report every
                // window as narrow the moment it is hidden, and would lay a
                // fader out for a box it is not in.
                if width <= 0.0 || height <= 0.0 {
                    return;
                }

                // The latest measurement stands: several reports inside one
                // frame are one answer arrived at in steps, and reporting each
                // of them is what the frame is here to stop.
                waiting.set(Some((width, height)));

                if asked.get().is_some() {
                    return;
                }

                let Some(window) = web_sys::window() else {
                    return;
                };

                if let Ok(id) = window.request_animation_frame(deferred.unchecked_ref()) {
                    asked.set(Some(id));
                }
            });

            self.observer = Some(
                ResizeObserver::new(callback.as_ref().unchecked_ref()).expect_throw("size watch"),
            );
            self._callback = Some(callback);
            self._frame_callback = Some(frame_callback);
        }

        let Some(element) = node.cast::<Element>() else {
            return;
        };

        // **Observed once, not once per render.** `observe` on an element
        // already being watched drops the observation and takes out a new one,
        // whose last reported size is nothing — so it reports again on the next
        // frame. Called from every `rendered`, as it is, that is a spurious
        // callback for every render of every watched component.
        if self.observed.as_ref() == Some(&element) {
            return;
        }

        if let Some(observer) = self.observer.as_ref() {
            observer.observe(&element);
            self.observed = Some(element);
        }
    }

    pub(crate) fn disconnect(&mut self) {
        self.observed = None;

        if let Some(observer) = self.observer.take() {
            observer.disconnect();
        }

        // The frame goes too, and before the closure it would call does: a
        // measurement waiting on a frame is a call into a closure this is about
        // to drop, which is the very thing this module is careful about.
        self.pending.set(None);

        if let (Some(id), Some(window)) = (self.frame.take(), web_sys::window()) {
            window.cancel_animation_frame(id).ok();
        }
    }
}

/// One entry's border box, which is what `getBoundingClientRect` used to answer
/// here: padding and border included, so every threshold written against the old
/// reading still means what it meant.
fn border_box(entry: &ResizeObserverEntry) -> Option<(f64, f64)> {
    if let Some(size) = entry.border_box_size().iter().next() {
        let size = size.unchecked_into::<ResizeObserverSize>();
        return Some((size.inline_size(), size.block_size()));
    }

    let rect = entry.content_rect();
    Some((rect.width(), rect.height()))
}
