# livemix

Live mixing application and possibly a future break out pure-rust pipewire
client.

## Examples

* [capture_sine](crates/livemix/examples/capture_sine.rs) sets up an input port
  and a timer which writes the captured data to a wav file.

## Testing

Logging timings:

```
cargo run --bin livemix --features log-timings --release
```

Feature variants:

* `spawn-blocking` - runs the audio backend in the blocking thread pool.

## Misc

* [First ever recorded sample](docs/sample.ogg).
