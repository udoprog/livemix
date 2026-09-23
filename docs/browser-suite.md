# Browser suite

Browser suite registration. Tests poll the observations they assert through
real WebDriver sessions. Native `web` tests cover pure helpers, not Yew
lifecycle or DOM mount ordering. For delayed initial sync, use
`e2e::Session::defer_next_channels`.

Register each plain `pub async fn` in `crates/e2e/tests/e2e/main.rs`, with any
`e2e::harness::Setup`
fields in parentheses. One binary and `e2e::harness` provide explicit browser
parallelism instead of libtest's per-core scheduling. Unregistered functions
remain unused and produce compiler diagnostics.

Runs save results; `--last-session` or `--session <name>` retries unfinished
work. Ctrl-C stops admission, lets active tests finish, and saves the session.

```text
cargo test -p e2e                       # everything
cargo test -p e2e -- --last-session     # remaining tests from the last run
cargo test -p e2e -- --session <name>   # remaining tests from a saved run
cargo test -p e2e -- mixer::            # matching filter
cargo test -p e2e -- --parallel 2       # two browsers
cargo test -p e2e -- --headed sessions  # visible browsers
cargo test -p e2e -- --list             # registered tests
```
