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
LIVEMIX_DEV_ORIGIN=http://localhost:8080 cargo run -p livemix -- --bind localhost:8140

# The frontend: serves the UI and proxies `/ws` to the backend (see Trunk.toml).
trunk serve
```

Then open `http://localhost:8080`. Set `LIVEMIX_DEV_ORIGIN` to the exact frontend
origin if you change its hostname or port. This optional development exception
only accepts loopback origins over loopback connections; forwarded headers are
not trusted. The dev build does not embed the frontend, so no
`trunk build` is needed first; edit and reload.

Only one livemix runs per desktop session. A second launch opens the existing
instance. For a secondary development desk on Linux, use `--no-single-instance`,
a private database, and private XDG data, config, state and cache directories.
Changing `--db` alone still shares recording and log directories: startup can
move recordings unknown to the new database and rotate the existing desk's logs.

Check `ss -ltnp` for unused backend and frontend ports first. The example below
uses 8141 and 8081; change both the backend address and proxy URL if needed.
Run the backend from the repository root:

```sh
scratch_desk=$(mktemp -d /tmp/livemix-desk.XXXXXX)
mkdir -p "$scratch_desk/xdg/data" "$scratch_desk/xdg/config" \
    "$scratch_desk/xdg/state" "$scratch_desk/xdg/cache"
XDG_DATA_HOME="$scratch_desk/xdg/data" \
XDG_CONFIG_HOME="$scratch_desk/xdg/config" \
XDG_STATE_HOME="$scratch_desk/xdg/state" \
XDG_CACHE_HOME="$scratch_desk/xdg/cache" \
LIVEMIX_DEV_ORIGIN=http://localhost:8081 \
cargo run -p livemix -- --bind localhost:8141 --no-single-instance \
    --db "$scratch_desk/desk.db"
```

In another terminal at the repository root, copy the Trunk config and adjust its
existing WebSocket proxy:

```sh
sed 's|ws://localhost:8140/ws|ws://localhost:8141/ws|' Trunk.toml > Trunk.secondary.toml
trunk serve --config Trunk.secondary.toml --port 8081 --no-autoreload
```

Stop both processes when finished and remove `Trunk.secondary.toml`. Keep the
scratch directory if you want to retain that desk's database and recordings.

## Shipping a single binary

The `bundle` feature embeds the compiled frontend (`crates/web/dist`) into the
server so it ships as one self-contained executable. Build the frontend first,
then the binary with the feature:

```
trunk build --release
cargo build -p livemix --release --features bundle
```

`kick install` builds the frontend and installs this binary with `cargo
install`, as configured in the `[install]` section of `Kick.toml`.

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

* [capture_sine](crates/client/examples/capture_sine/main.rs) is a PipeWire
  client that records its input to a WAV file.

## Timing diagnostics

To include detailed timing logs:

```
cargo run --bin livemix --features timings --release
```

## Project history

* [First ever recorded sample](docs/sample.ogg).
