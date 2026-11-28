# client

[<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
[<img alt="crates.io" src="https://img.shields.io/crates/v/client.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/client)
[<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-client-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/client)
[<img alt="build status" src="https://img.shields.io/github/actions/workflow/status/udoprog/livemix/ci.yml?branch=main&style=for-the-badge" height="20">](https://github.com/udoprog/livemix/actions?query=branch%3Amain)
[<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)

A pure Rust PipeWire client built on `protocol`, `pod`, and `system`.

Handles the daemon connection, graph discovery, client nodes, ports, and the
shared memory where each processing cycle's audio and MIDI buffers live —
without linking against `libpipewire`.

<br>

## Overview

* [`Stream`]: drives the PipeWire native protocol connection, tracks
  registry globals, links, and metadata, and emits [`events`].
* [`ClientNode`] / [`ClientNodes`]: manages client nodes, negotiated formats,
  graph [`Clock`] state, and [`PeerActivation`] signaling.
* [`Ports`] / [`Port`] / [`PortMix`]: manages port buffers, mixes, and
  per-cycle [`PortInputBuffer`] / [`PortOutputBuffer`] handovers.
* [`memory`]: maps and manages shared-memory pools exchanged with the
  PipeWire daemon.
* [`GraphNode`], [`GraphPort`], [`GraphConnection`], [`GraphSettings`]:
  inspects and modifies the PipeWire graph and clock configuration.

See the [`capture_sine`](https://github.com/udoprog/livemix/blob/main/crates/client/examples/capture_sine/main.rs)
example for a standalone PipeWire client that records its input to a WAV
file.

[`Stream`]: https://docs.rs/client/latest/client/struct.Stream.html
[`events`]: https://docs.rs/client/latest/client/events/index.html
[`ClientNode`]: https://docs.rs/client/latest/client/struct.ClientNode.html
[`ClientNodes`]: https://docs.rs/client/latest/client/struct.ClientNodes.html
[`Clock`]: https://docs.rs/client/latest/client/struct.Clock.html
[`PeerActivation`]: https://docs.rs/client/latest/client/struct.PeerActivation.html
[`Ports`]: https://docs.rs/client/latest/client/struct.Ports.html
[`Port`]: https://docs.rs/client/latest/client/struct.Port.html
[`PortMix`]: https://docs.rs/client/latest/client/struct.PortMix.html
[`PortInputBuffer`]: https://docs.rs/client/latest/client/struct.PortInputBuffer.html
[`PortOutputBuffer`]: https://docs.rs/client/latest/client/struct.PortOutputBuffer.html
[`memory`]: https://docs.rs/client/latest/client/memory/index.html
[`GraphNode`]: https://docs.rs/client/latest/client/struct.GraphNode.html
[`GraphPort`]: https://docs.rs/client/latest/client/struct.GraphPort.html
[`GraphConnection`]: https://docs.rs/client/latest/client/struct.GraphConnection.html
[`GraphSettings`]: https://docs.rs/client/latest/client/struct.GraphSettings.html
