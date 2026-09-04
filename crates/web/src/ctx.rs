//! Reading state that a `ContextProvider` above a component hands down, without
//! the panic that `use_context::<T>().expect(...)` or
//! `link.context::<T>(cb).expect(...)` reach for by default. See `AGENTS.md`,
//! "Panicking is banned": a missing provider is a bug in the tree above this
//! component, not a runtime condition, so the component renders with
//! [`ContextFallback::fallback`] instead of taking the whole desk down over it.
//! The miss is still logged, once per type, so the bug is not silent.
//!
//! `use_ctx` runs on every render - on the frame rate, for anything watching a
//! meter - so a miss must not become a per-render cost. The fallback is built
//! once per type per thread and handed out as a clone thereafter; every
//! [`ContextFallback`] implementor here is `Rc`-backed, so that clone is a
//! pointer copy, not a rebuild. See [`cached_fallback`].

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use yew::html::Scope;
use yew::prelude::*;

use crate::components::{AnalyzerConfig, MeterConfig, MixView, SurfaceView, TemplateView};
use crate::error::{Error, ErrorSink};
use crate::l10n::{L10n, Locale};
use crate::state::{Global, GlobalSamples};
use crate::ui::{Carry, OpenWindows, PortalHost};

/// What a context type falls back to when nothing above provides it, and how
/// loud to be about it. Every implementor here is cheap to clone (`Rc`-backed),
/// which [`cached_fallback`] relies on to build it only once.
pub(crate) trait ContextFallback: Sized {
    fn fallback() -> Self;

    /// `true` when a miss is a functional failure rather than a cosmetic one -
    /// the component still renders, but silently does nothing a user pressing
    /// it would expect. Escalates the once-per-type log from `warn!` to
    /// `error!`. Defaults to cosmetic.
    const SEVERE: bool = false;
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

    // A detached `Global` renders fine, but every press a component makes
    // through it reaches no server: the desk looks alive and quietly does
    // nothing. That is still better than taking the page down, but it wants a
    // louder log than a cosmetic miss like `L10n`.
    const SEVERE: bool = true;
}

impl ContextFallback for AnalyzerConfig {
    fn fallback() -> Self {
        AnalyzerConfig::default()
    }
}

impl ContextFallback for GlobalSamples {
    fn fallback() -> Self {
        GlobalSamples::new()
    }

    // Same reasoning as `Global`: a detached sample buffer renders (as silence)
    // rather than dying, but a meter reading it is showing nothing real.
    const SEVERE: bool = true;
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

impl ContextFallback for TemplateView {
    fn fallback() -> Self {
        TemplateView::detached()
    }
}

impl ContextFallback for Carry {
    fn fallback() -> Self {
        Carry::new(None, Callback::noop())
    }
}

impl ContextFallback for MeterConfig {
    fn fallback() -> Self {
        MeterConfig::default()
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
        warn_once::<T>();
        cached_fallback::<T>()
    })
}

/// Read `T` from context in a struct component's `create`. The returned handle
/// is `None` on the fallback path, since there is no subscription to hold.
pub(crate) fn link_ctx<C, T>(
    link: &Scope<C>,
    callback: Callback<T>,
) -> (T, Option<ContextHandle<T>>)
where
    C: Component,
    T: ContextFallback + Clone + PartialEq + 'static,
{
    match link.context::<T>(callback) {
        Some((value, handle)) => (value, Some(handle)),
        None => {
            warn_once::<T>();
            (cached_fallback::<T>(), None)
        }
    }
}

/// [`ContextFallback::fallback`], built once per `T` per thread and cloned out
/// thereafter. `T::fallback()` is not always cheap - `L10n::new` parses the
/// whole of `en-US.ftl`, `Global::detached` builds a fresh `GlobalState` - and
/// a genuinely missing provider must not turn into re-parsing that on every
/// render of every affected component.
fn cached_fallback<T>() -> T
where
    T: ContextFallback + Clone + 'static,
{
    thread_local! {
        static CACHE: RefCell<HashMap<TypeId, Box<dyn Any>>> = RefCell::new(HashMap::new());
    }

    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();

        if let Some(value) = cache
            .get(&TypeId::of::<T>())
            .and_then(|boxed| boxed.downcast_ref::<T>())
        {
            return value.clone();
        }

        let value = T::fallback();
        cache.insert(TypeId::of::<T>(), Box::new(value.clone()));
        value
    })
}

fn warn_once<T>()
where
    T: ContextFallback,
{
    thread_local! {
        static WARNED: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
    }

    let name = type_name::<T>();

    let already_warned = WARNED.with(|warned| !warned.borrow_mut().insert(name));

    if already_warned {
        return;
    }

    if T::SEVERE {
        tracing::error!("missing context: {name} (falling back to a detached value)");
    } else {
        tracing::warn!("missing context: {name}");
    }
}
