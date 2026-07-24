# English (en-US) — the source language and the fallback for any key a
# translation is missing. Keys are grouped by the component that uses them.

## Navigation (main.rs)

nav-mix = Mix
nav-ports = Ports
nav-buses = Buses
nav-routing = Routing
nav-inputs = Inputs
nav-outputs = Outputs

## Status bar (main.rs)

status-connected = Connected
status-disconnected = Disconnected
status-ready = Ready
status-not-ready = Not ready
status-dsp = DSP
status-health = Health
status-health-open = DSP health — click for details
status-health-reset = Reset counters
status-health-underruns = Underruns
status-health-underruns-hint = A connected source could not supply a full block of audio this cycle, so silence was played. Usually a source that stalled or fell behind.
status-health-underwrites = Underwrites
status-health-underwrites-hint = An output port was filled with less than a full cycle of audio and the remainder was silenced. Points at the mix or output stage running short.
status-health-skipped = Skipped inputs
status-health-skipped-hint = A connected input was never processed in a cycle because its data was not ready in time, contributing silence for that cycle.
status-health-dropped = Dropped routes
status-health-dropped-hint = A source's contribution was discarded because the output it feeds had already been finalized earlier in the same cycle.
status-health-deferred = Deferred outputs
status-health-deferred-hint = An output port had no free buffer and its processing was pushed to a later pass, risking a short or silent output. Often a slow downstream sink.

## Toolbar / shared

toolbar-error = Error
dismiss = Dismiss

## Not found page (main.rs)

not-found = There is nothing here

## Errors (error.rs Message)

err-websocket = WebSocket Error
err-missing-window = Missing window
err-reading-viewport = Reading viewport
err-positioning-menu = Positioning menu
err-decoding-state = Decoding state update
err-decoding-samples = Decoding output samples
