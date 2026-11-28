# system

[<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
[<img alt="crates.io" src="https://img.shields.io/crates/v/system.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/system)
[<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-system-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/system)
[<img alt="build status" src="https://img.shields.io/github/actions/workflow/status/udoprog/livemix/ci.yml?branch=main&style=for-the-badge" height="20">](https://github.com/udoprog/livemix/actions?query=branch%3Amain)
[<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)

Low-level OS and platform integration primitives for `livemix` and its
audio backends.

<br>

## Overview

* **Unix I/O primitives** (`unix`): `Poll`, `EventFd`, `TimerFd`, and
  `UnixStream` (with ancillary file descriptor passing) used by the PipeWire
  backend.
* **Buffered I/O** (all platforms): [`RecvBuf`], [`SendBuf`], and
  [`WouldBlock`] for non-blocking framed socket transfers.
* **Cross-platform helpers** (`std`):
  * `Wake`: a non-blocking wakeup doorbell that integrates with an audio
    backend's native wait loop.
  * `interfaces`: enumerates active local network interfaces and bindable IP
    addresses.
  * `identity`: queries the current process user name and host name.
* **Windows helpers** (`windows`): `com` thread apartment initialization.

[`RecvBuf`]: https://docs.rs/system/latest/system/struct.RecvBuf.html
[`SendBuf`]: https://docs.rs/system/latest/system/struct.SendBuf.html
[`WouldBlock`]: https://docs.rs/system/latest/system/enum.WouldBlock.html
