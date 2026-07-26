# English (en-US) — the source language and the fallback for any key a
# translation is missing. Keys are grouped by the component that uses them.

## Navigation (main.rs)

nav-mix = Mix
nav-routing = Routing
nav-inputs = Inputs
nav-outputs = Outputs

## Status bar (main.rs)

status-connected = Connected
status-disconnected = Disconnected
status-dsp = DSP
status-dsp-open = DSP cycle times and health — click for details
status-dsp-min = Fastest cycle
status-dsp-avg = Average cycle
status-dsp-max = Slowest cycle
status-health = Health
status-meters = Meter settings
status-health-reset = Reset counters
status-health-input-xruns = Input xruns
status-health-input-xruns-hint = A connected source had no audio ready when the cycle ran, so silence was mixed in its place. Usually a source that stalled or fell behind.
status-health-output-xruns = Output xruns
status-health-output-xruns-hint = An output port had no free buffer when the cycle ran, so it produced nothing at all that cycle. Often a slow downstream sink.
status-health-input-size = Input size mismatch
status-health-input-size-hint = A source delivered a block that was not exactly one cycle long, so audio was truncated or padded with silence. Points at a rate or quantum disagreement.
status-health-output-size = Output size mismatch
status-health-output-size-hint = An output buffer was too small to hold a whole cycle, so the tail of the block was dropped. Points at a negotiated buffer size below the graph quantum.
status-health-output-stalled = Peer stalled
status-health-output-stalled-hint = A downstream sink had not read the block it was handed before the next one overwrote it, so a whole cycle was dropped unread. The pool never runs dry and no buffer goes missing, so this is the only counter that moves. Usually a sink that cannot keep pace with the graph, such as bluetooth.
status-health-output-inactive = Output inactive
status-health-output-inactive-hint = An output port took no part in the cycle because its format was not negotiated or it had no buffers yet, so its peers re-read the previous block. Expected briefly while a link is being set up; sustained counts mean a port never finished negotiating.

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
err-updating-plugins = Updating plugin chain
err-updating-config = Updating channel configuration
err-updating-mix = Updating mix state
err-updating-port = Updating port
err-updating-bus = Updating bus
err-updating-routing = Updating routing
err-updating-graph-links = Updating graph links
err-updating-control-groups = Updating control groups
err-closing-rta = Closing realtime analyzer
err-saving-layout = Saving mixer layout
