# livemix

Live mixing application and possibly a future break out pure-rust pipewire
client.

## Development

The server and the web frontend run as two processes. In separate terminals:

```
# The backend: serves the `/ws` websocket on localhost:8140.
cargo run -p livemix

# The frontend: serves the UI and proxies `/ws` to the backend (see Trunk.toml).
trunk serve
```

Then open the URL Trunk prints. The dev build does not embed the frontend, so no
`trunk build` is needed first — edit and reload.

## Shipping a single binary

The `bundle` feature embeds the compiled frontend (`crates/web/dist`) into the
server so it ships as one self-contained executable. Build the frontend first,
then the binary with the feature:

```
trunk build --release
cargo build -p livemix --release --features bundle
```

The resulting binary serves both the UI and `/ws` on the bind address (default
`localhost:8140`).

## Documentation

The book lives in [docs/](docs/) and is built with [mdbook]:

```
mdbook serve docs
```

[mdbook]: https://rust-lang.github.io/mdBook/

## Examples

* [capture_sine](crates/livemix/examples/capture_sine.rs) sets up an input port
  and a timer which writes the captured data to a wav file.

## Testing

Logging timings:

```
cargo run --bin livemix --features timings --release
```

Feature variants:

* `spawn-blocking` - runs the audio backend in the blocking thread pool.

## Misc

* [First ever recorded sample](docs/sample.ogg).
