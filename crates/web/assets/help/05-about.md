id: about
title: About livemix
kind: reference
version: 0.0.0

livemix is a low-latency mixer for [PipeWire]. It is one process holding a
realtime audio engine, a SQLite-backed configuration store and a websocket API,
and a browser-based mixing surface that talks to it.

It is a *mixer* rather than a patchbay: audio arrives on **input ports**, is
summed into **buses**, and leaves through **output ports**, with a fader, a
meter and a chain of effects at each stage. What livemix is connected to in the
wider PipeWire graph is remembered, so a device that is unplugged and plugged
back in comes back to the same strip.

This manual is written alongside the code and describes what livemix does now.
If the two ever disagree, the code is right and the manual is a bug.

## Where things are

| Crate | What it is |
| --- | --- |
| `api` | The wire contract, and every shared value type. |
| `livemix` | The server: audio backend, shared state, persistence, websockets. |
| `web` | The mixing surface, a Yew application compiled to WebAssembly. |
| `dsp` | Plugin descriptors and DSP primitives. |
| `client`, `protocol`, `pod` | A pure-Rust PipeWire client and its wire format. |
| `systray` | The tray icon, and the per-platform backends behind it. |

[PipeWire]: https://pipewire.org
