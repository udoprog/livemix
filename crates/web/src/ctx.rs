//! Reading state that a `ContextProvider` above a component hands down, without
//! the panic that `use_context::<T>().expect(...)` or
//! `link.context::<T>(cb).expect(...)` reach for by default. See `AGENTS.md`,
//! "Panicking is banned": a missing provider is a bug in the tree above this
//! component, not a runtime condition, so the component renders with
//! [`ContextFallback::fallback`] instead of taking the whole desk down over it.
//! The miss is still logged, once per type, so the bug is not silent.

use std::any::type_name;
use std::cell::RefCell;
use std::collections::HashSet;

use yew::html::Scope;
use yew::prelude::*;

use crate::components::{MixView, SurfaceView};
use crate::error::{Error, ErrorSink};
use crate::l10n::{L10n, Locale};
use crate::state::Global;
use crate::ui::{OpenWindows, PortalHost};

/// What a context type falls back to when nothing above provides it.
pub(crate) trait ContextFallback: Sized {
    fn fallback() -> Self;
}

impl ContextFallback for ErrorSink {
    fn fallback() -> Self {
        ErrorSink::new(Callback::from(|error: Error| {
            tracing::error!("{error} (no ErrorSink in context to report it to)");
        }))
    }
}

impl ContextFallback for Global {
    fn fallback() -> Self {
        Global::detached(ErrorSink::fallback())
    }
}

impl ContextFallback for L10n {
    fn fallback() -> Self {
        L10n::new(Locale::DEFAULT)
    }
}

impl ContextFallback for PortalHost {
    fn fallback() -> Self {
        PortalHost::body()
    }
}

impl ContextFallback for OpenWindows {
    fn fallback() -> Self {
        OpenWindows::detached()
    }
}

impl ContextFallback for MixView {
    fn fallback() -> Self {
        MixView::detached()
    }
}

impl ContextFallback for SurfaceView {
    fn fallback() -> Self {
        SurfaceView::detached()
    }
}

/// Read `T` from context in a function component.
#[hook]
pub(crate) fn use_ctx<T>() -> T
where
    T: ContextFallback + Clone + PartialEq + 'static,
{
    let value = use_context::<T>();
    value.unwrap_or_else(|| {
        warn_once(type_name::<T>());
        T::fallback()
    })
}

/// Read `T` from context in a struct component's `create`. The returned handle
/// is `None` on the fallback path, since there is no subscription to hold.
pub(crate) fn link_ctx<C, T>(link: &Scope<C>, callback: Callback<T>) -> (T, Option<ContextHandle<T>>)
where
    C: Component,
    T: ContextFallback + Clone + PartialEq + 'static,
{
    match link.context::<T>(callback) {
        Some((value, handle)) => (value, Some(handle)),
        None => {
            warn_once(type_name::<T>());
            (T::fallback(), None)
        }
    }
}

fn warn_once(name: &'static str) {
    thread_local! {
        static WARNED: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
    }

    WARNED.with(|warned| {
        if warned.borrow_mut().insert(name) {
            tracing::warn!("missing context: {name}");
        }
    });
}
