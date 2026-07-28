# Running livemix

## Development

The server and the frontend run as two processes.

```sh
# The backend: serves the /ws websocket on localhost:8140.
cargo run -p livemix

# The frontend: serves the UI and proxies /ws to the backend (see Trunk.toml).
trunk serve --config Trunk.toml
```

Then open the URL trunk prints. The development build does not embed the
frontend, so no `trunk build` is needed first — edit and reload.

## A single binary

The `bundle` feature embeds the compiled frontend into the server, so it ships
as one self-contained executable. Build the frontend first:

```sh
trunk build --release
cargo build -p livemix --release --features bundle
```

The binary then serves both the UI and `/ws` on its bind address, which defaults
to `localhost:8140`.

## Where configuration lives

Everything livemix remembers — ports, buses, DCAs, links, plugin chains,
sessions and the application-level settings — is in one SQLite database, at
`<config_dir>/livemix.db` unless `--db` says otherwise. Nothing is stored
outside it except the two desktop-integration files described below, which are
not livemix's own state so much as the desktop's.

## Installing into the desktop

`livemix --install` writes a desktop entry and an icon under `$XDG_DATA_HOME`
(by default `~/.local/share`) so that a launcher lists livemix.
`livemix --uninstall` removes both; removing nothing is a success, since the
flag is a statement about the end state rather than an action.

This is not autostart. Starting with the session is a *separate* desktop entry,
written to `$XDG_CONFIG_HOME/autostart/`, and it is switched on from the
settings window — or from the session's own startup settings, which livemix
reads back rather than caching, because they are equally the truth.

## Feature flags

| Feature | What it does |
| --- | --- |
| `bundle` | Embeds the compiled frontend into the binary. |
| `timings` | Logs per-cycle timings from the audio backend. |
| `spawn-blocking` | Runs the audio backend on the blocking thread pool. |

## Tests

```sh
cargo test --workspace

# Browser tests, which drive a real Firefox through geckodriver.
trunk build && cargo test -p e2e
```
