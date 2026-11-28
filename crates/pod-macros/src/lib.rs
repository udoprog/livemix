//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/pod-macros.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/pod-macros)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-pod--macros-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/pod-macros)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)
//!
//! Procedural derive macros for the `pod` crate.
//!
//! Provides `#[derive(Readable)]` and `#[derive(Writable)]` for serializing and
//! deserializing Rust structs as PipeWire SPA POD structs or objects (using
//! `#[pod(object(type = ..., id = ...))]` and `#[pod(property(key = ...))]`).
//!
//! Most users should depend on `pod` directly, which re-exports both derive
//! macros alongside the `Readable` and `Writable` traits.

#![no_std]
#![allow(clippy::needless_late_init)]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

use proc_macro::TokenStream;

mod pod;
use self::pod::Ctxt;

mod toks;
use self::toks::Toks;

mod attrs;

#[proc_macro_derive(Readable, attributes(pod))]
pub fn derive_readable(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);

    let cx = pod::Ctxt::new();

    if let Ok(stream) = pod::readable(&cx, input)
        && !cx.has_errors()
    {
        return stream.into();
    }

    cx.into_errors().into()
}

#[proc_macro_derive(Writable, attributes(pod))]
pub fn derive_writable(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);

    let cx = pod::Ctxt::new();

    if let Ok(stream) = pod::writable(&cx, input)
        && !cx.has_errors()
    {
        return stream.into();
    }

    cx.into_errors().into()
}
