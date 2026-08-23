//! Watching how big one element actually is.
//!
//! A window with a rail of tabs down its side needs the rail on top once it is
//! too narrow to read a page beside one, and how narrow that is depends on the
//! window rather than on the screen: the same settings window is wide in the
//! centre dock and narrow at the side. A fader has the same question in both
//! axes at once — how tall a thumb may stand, how many marks of its scale there
//! is room to draw — and neither answer is a fact about the page.
//!
//! That is what CSS container queries are for, and they cannot be used here.
//! `container-type` implies `contain: layout`, which makes the element a
//! containing block for `position: fixed` descendants, and these windows hold
//! several, since every menu in the app is fixed and placed from viewport
//! coordinates. Declaring a container would put the clock's buffer-size menu
//! somewhere else on the screen entirely. A query also cannot restyle the
//! container itself, which is the element whose columns have to change.
//!
//! So the measurement is taken explicitly and handed back.

use js_sys::Array;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use web_sys::{Element, ResizeObserver, ResizeObserverEntry, ResizeObserverSize};
use yew::prelude::*;

/// A [`ResizeObserver`] on one element, reporting what it measures.
///
/// Held for as long as the component is on screen, and **it takes itself off**;
/// see the `Drop` below.
pub(crate) struct SizeWatch {
    observer: Option<ResizeObserver>,
    /// What is already being watched, so a re-render does not take the
    /// observation out and put it back; see [`SizeWatch::watch`].
    observed: Option<Element>,
    /// Held only so it outlives the registration, which the observer above is
    /// what ends.
    _callback: Option<Closure<dyn FnMut(Array)>>,
}

/// **The watch ends with the thing that owns it, without anybody remembering.**
///
/// It used to be up to each component to call [`SizeWatch::disconnect`] from its
/// own `destroy`, and four of the five did. The fifth is the tracks window,
/// which is closed and opened as often as anything in the application — and
/// what happens to a `ResizeObserver` whose `Closure` is dropped with a
/// notification still to be delivered is not a missed callback but a panic:
/// *closure invoked recursively or after being dropped*, out of a resize, with
/// nothing on screen to say which component had gone.
///
/// A component owns the watch and the watch disappears with it. That is the
/// rule the rest of the application keeps for anything registered with the
/// browser, and the four explicit calls stay because they are the same act a
/// moment earlier — at `destroy`, which is when a component stops being on
/// screen rather than when its memory is given back — and `disconnect` is
/// idempotent.
impl Drop for SizeWatch {
    fn drop(&mut self) {
        // Before the fields go, so the observer is detached while the closure it
        // would call is still alive to be called.
        self.disconnect();
    }
}

impl SizeWatch {
    pub(crate) const fn new() -> Self {
        Self {
            observer: None,
            observed: None,
            _callback: None,
        }
    }

    /// Start watching `node`, or keep watching it, reporting whether it is
    /// narrower than a threshold.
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
        self.watch(
            node,
            Callback::from(move |(width, _): (f64, f64)| on_width.emit(width)),
        );
    }

    /// Both axes, for a control that is laid out against each of them.
    ///
    /// A fader is the case: how tall its thumb stands is a share of the width it
    /// is drawn at, capped by the travel it would otherwise eat, so neither
    /// number answers on its own.
    ///
    /// **The size comes off the entry, never off the element.** A callback that
    /// asks `getBoundingClientRect` forces the browser to lay the page out then
    /// and there, and it does it once per watched element per frame — which
    /// while a window is being dragged is a layout flush per fader per frame,
    /// and is what made resizing a mixer crawl. The observer has already
    /// measured; the entry is that measurement.
    pub(crate) fn watch(&mut self, node: &NodeRef, on_size: Callback<(f64, f64)>) {
        if self.observer.is_none() {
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

                on_size.emit((width, height));
            });

            self.observer = Some(
                ResizeObserver::new(callback.as_ref().unchecked_ref()).expect_throw("size watch"),
            );
            self._callback = Some(callback);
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
    }
}

/// One entry's border box, which is what `getBoundingClientRect` used to answer
/// here: padding and border included, so every threshold written against the old
/// reading still means what it meant.
///
/// The two sizes are *logical* — inline and block — which are width and height
/// for everything watched here, none of which is in a vertical writing mode. The
/// content box is the fallback, for the rare browser that reports one and not
/// the other; it is a little smaller wherever the element has padding, which is
/// worth having over no reading at all.
fn border_box(entry: &ResizeObserverEntry) -> Option<(f64, f64)> {
    if let Some(size) = entry.border_box_size().iter().next() {
        let size = size.unchecked_into::<ResizeObserverSize>();
        return Some((size.inline_size(), size.block_size()));
    }

    let rect = entry.content_rect();
    Some((rect.width(), rect.height()))
}
