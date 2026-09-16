//! Watching how big one element actually is.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::Array;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use web_sys::{Element, ResizeObserver, ResizeObserverEntry, ResizeObserverSize};
use yew::prelude::*;

/// Device pixels per CSS pixel, read fresh each call since it can change --
/// a window dragged to another display -- without any resize of the element
/// being measured.
pub(crate) fn device_pixel_ratio() -> f64 {
    web_sys::window()
        .map(|window| window.device_pixel_ratio())
        .filter(|dpr| dpr.is_finite() && *dpr > 0.0)
        .unwrap_or(1.0)
}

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

    /// Start watching `node`, or keep watching it, reporting how wide it is.
    pub(crate) fn measure(&mut self, node: &NodeRef, on_width: Callback<f64>) {
        self.watch(
            node,
            Callback::from(move |(width, _): (f64, f64)| on_width.emit(width)),
        );
    }

    /// Both axes, for a control that is laid out against each of them.
    pub(crate) fn watch(&mut self, node: &NodeRef, on_size: Callback<(f64, f64)>) {
        if self.observer.is_none() {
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

                if width <= 0.0 || height <= 0.0 {
                    return;
                }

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

/// How wide one element is, for a function component that lays itself out
/// against its own width. The watch lives as long as the component holding the
/// hook, and reports `0.0` until the first measurement arrives.
///
/// The last reading is kept beside the watch rather than read back off the
/// state handle: the callback is installed once, on the first render, so the
/// handle it captured answers with that render's width forever after.
#[hook]
pub(crate) fn use_width(node: &NodeRef) -> f64 {
    let width = use_state(|| 0.0f64);
    let watch = use_mut_ref(SizeWatch::new);
    let last = use_mut_ref(|| f64::NAN);

    {
        let width = width.clone();
        let node = node.clone();
        let watch = watch.clone();

        use_effect(move || {
            watch.borrow_mut().measure(
                &node,
                Callback::from(move |measured: f64| {
                    if *last.borrow() == measured {
                        return;
                    }

                    *last.borrow_mut() = measured;
                    width.set(measured);
                }),
            );
        });
    }

    *width
}
