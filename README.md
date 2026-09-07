# livemix

A low-latency audio and MIDI mixer with a Rust audio engine and a browser
interface. Connect devices and applications, mix with buses and effects, record
tracks, and map hardware controllers.

Open **Help** in the toolbar's windows menu for the
[getting-started guide](crates/web/assets/help/00-introduction.md) and manual.

## Development

The server and the web frontend run as two processes. In separate terminals:

```
# Backend: use the fixed address expected by Trunk's proxy.
cargo run -p livemix -- --bind localhost:8140

# The frontend: serves the UI and proxies `/ws` to the backend (see Trunk.toml).
trunk serve
```

Then open the URL Trunk prints. The dev build does not embed the frontend, so no
`trunk build` is needed first; edit and reload.

Only one livemix runs per desktop session. A second launch opens the existing
instance. To run multiple instances, pass `--no-single-instance` and use
separate `--db` files.

## Shipping a single binary

The `bundle` feature embeds the compiled frontend (`crates/web/dist`) into the
server so it ships as one self-contained executable. Build the frontend first,
then the binary with the feature:

```
trunk build --release
cargo build -p livemix --release --features bundle
```

The binary serves the UI and `/ws` on localhost at an automatically selected
port, logged at startup. Change it in **Settings > Address**.

On Linux, `livemix --install` installs the desktop launcher and D-Bus
activation files. The launcher, tray icon and subsequent `livemix` commands
open the running interface.

## Documentation

The manual lives in [crates/web/assets/help/](crates/web/assets/help/), with one
Markdown file per page. It is embedded in the frontend. Add a file to add a page;
the filename's numeric prefix determines its position in the contents.

Write labels as short names or actions. Use hints to explain the choice or next
step, and the manual for procedures and reference material. Keep UI terms
consistent across all three.

## Examples

* [capture_sine](crates/livemix/examples/capture_sine.rs) sets up an input port
  and a timer which writes the captured data to a wav file.

## Timing diagnostics

To include detailed timing logs:

```
cargo run --bin livemix --features timings --release
```

## Project history

* [First ever recorded sample](docs/sample.ogg).
