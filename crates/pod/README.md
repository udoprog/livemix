# pod

[<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
[<img alt="crates.io" src="https://img.shields.io/crates/v/pod.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/pod)
[<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-pod-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/pod)
[<img alt="build status" src="https://img.shields.io/github/actions/workflow/status/udoprog/livemix/ci.yml?branch=main&style=for-the-badge" height="20">](https://github.com/udoprog/livemix/actions?query=branch%3Amain)
[<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)

Pure Rust, `no_std`-compatible implementation of PipeWire's
[SPA POD](https://docs.pipewire.org/page_spa_pod.html) (Plain Old Data)
binary serialization format.

POD is the typed, 8-byte-aligned wire representation used throughout the
[PipeWire native protocol](https://docs.pipewire.org/page_native_protocol.html)
for parameters, events, properties, and structured messages.

<br>

## Features

* **No-std friendly**: works with fixed stack buffers via [`array()`]
  ([`ArrayBuf`]) or borrowed slices via [`slice()`] ([`Slice`]); enable the
  `alloc` feature for heap-backed [`dynamic()`] ([`DynamicBuf`]) buffers.
* **Typed encoding & decoding**: implement or derive [`Readable`] and
  [`Writable`] for structs and SPA objects (see [`__derives`] for attribute
  documentation).
* **Structured builders & readers**: build and inspect POD primitives,
  [`Struct`], [`Object`], [`Array`], [`Choice`], [`Sequence`], and dynamic
  [`Value`]s without intermediate allocations.

<br>

## Examples

```rust
use pod::{Readable, Writable};

#[derive(Debug, PartialEq, Readable, Writable)]
struct Sample<'de> {
    channels: u32,
    label: &'de str,
}

let mut buf = pod::array();
buf.as_mut().write(Sample {
    channels: 2,
    label: "stereo",
})?;

let decoded = buf.as_ref().read::<Sample>()?;
assert_eq!(
    decoded,
    Sample {
        channels: 2,
        label: "stereo",
    }
);
```

[`array()`]: https://docs.rs/pod/latest/pod/fn.array.html
[`ArrayBuf`]: https://docs.rs/pod/latest/pod/struct.ArrayBuf.html
[`slice()`]: https://docs.rs/pod/latest/pod/fn.slice.html
[`Slice`]: https://docs.rs/pod/latest/pod/struct.Slice.html
[`dynamic()`]: https://docs.rs/pod/latest/pod/fn.dynamic.html
[`DynamicBuf`]: https://docs.rs/pod/latest/pod/struct.DynamicBuf.html
[`Readable`]: https://docs.rs/pod/latest/pod/trait.Readable.html
[`Writable`]: https://docs.rs/pod/latest/pod/trait.Writable.html
[`__derives`]: https://docs.rs/pod/latest/pod/__derives/index.html
[`Struct`]: https://docs.rs/pod/latest/pod/struct.Struct.html
[`Object`]: https://docs.rs/pod/latest/pod/struct.Object.html
[`Array`]: https://docs.rs/pod/latest/pod/struct.Array.html
[`Choice`]: https://docs.rs/pod/latest/pod/struct.Choice.html
[`Sequence`]: https://docs.rs/pod/latest/pod/struct.Sequence.html
[`Value`]: https://docs.rs/pod/latest/pod/struct.Value.html
