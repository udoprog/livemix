id: audio-system
title: livemix and PipeWire
kind: reference
version: 0.0.0

On Linux, livemix uses PipeWire to connect to audio devices and applications.
Select the audio backend in **Settings > Audio**.

## Devices and the graph

PipeWire's **graph** contains devices, application streams and their
connections. Each device or stream is a **node** with one or more **ports**.

livemix publishes its own input and output ports in this graph. Connect
applications and hardware to them in **Routing**: sources are rows and
destinations are columns. Click an intersection to connect it.

These connections are saved as matching rules, so they can return when a
device is reconnected or an application restarts.
See [Port matching](port-matching) to inspect or edit them.

## Make a channel selectable by applications

In an input or output strip's settings, enable **Separate device** to publish
it as its own PipeWire node. Applications can then select it by name in their
device lists, and the system can use it as a default device.

Without this setting, the port remains available for routing on the main
livemix node. A separate device adds one graph hop of latency.

## Buffer size and sample rate

**Settings > Audio** shows the current graph clock and lets you request a
buffer size and sample rate.

Smaller buffers reduce latency but leave less time for processing. If audio
drops out, check **DSP health** and try a larger buffer.

The graph clock is shared with other applications. **Apply once** sets the
requested size now; **Enforce while running** reapplies it if something else
changes it. To release a forced size, choose **Auto** and apply it.
A forced size can remain after livemix exits.

## Browser and server

The server runs the mix; the browser displays and controls it. Closing a
browser does not stop processing. Multiple browsers can use the same server.

See [Running livemix](running) for startup and access settings.
