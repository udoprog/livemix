# livemix

Live mixing application and possibly a future break out pure-rust pipewire
client.

## Development

The server and the web frontend run as two processes. In separate terminals:

```
# The backend. `--bind` is needed here and only here: livemix listens on a port
# the system picks unless it is told otherwise, and Trunk proxies to a fixed one.
cargo run -p livemix -- --bind localhost:8140

# The frontend: serves the UI and proxies `/ws` to the backend (see Trunk.toml).
trunk serve
```

Then open the URL Trunk prints. The dev build does not embed the frontend, so no
`trunk build` is needed first; edit and reload.

Only one livemix runs per desktop session: a second `cargo run` hands over to the
first and opens its UI instead of starting beside it. Pass `--no-single-instance`
to run two deliberately, and give them separate `--db` files while you are at
it.

## Shipping a single binary

The `bundle` feature embeds the compiled frontend (`crates/web/dist`) into the
server so it ships as one self-contained executable. Build the frontend first,
then the binary with the feature:

```
trunk build --release
cargo build -p livemix --release --features bundle
```

The resulting binary serves both the UI and `/ws` on the bind address, which
defaults to `localhost` on a port the system picks; the address it settled on is
in the first line it logs. `livemix --install` puts it in the desktop's menu and
registers it for D-Bus activation, after which the launcher, the tray icon and
running `livemix` again all open the UI without anybody having to know the port.
Where it listens can be set from the settings window, which is also where a fixed
port is chosen.

## Documentation

The manual is **in livemix**, behind Help in the status bar's windows menu. It
lives in [crates/web/assets/help/](crates/web/assets/help/), one markdown file
per page, embedded into the frontend and read where the desk it describes is —
which is the only place a reader has both of them at once. Adding a page is
adding a file; the filename's number is where it sits in the contents.

It was an mdbook under `docs/`, built and read separately.

## Examples

* [capture_sine](crates/livemix/examples/capture_sine.rs) sets up an input port
  and a timer which writes the captured data to a wav file.

## Testing

Logging timings:

```
cargo run --bin livemix --features timings --release
```

## Misc

* [First ever recorded sample](docs/sample.ogg).
