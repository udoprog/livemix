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

## Latency compensation

**Settings > Latency** controls the delay reported to apps, so video can
follow the sound. Changes take effect while playback continues.

Under **Devices used for compensation**, select the connected devices you
want apps to follow. Turning a device off here does not disconnect it or
change its volume. The choice is remembered by the device's name when it
reconnects. Only devices reached by an input contribute to that input's delay.

With several selected devices, the reported delay is a range. PipeWire uses
its midpoint for playback timing. Enable **Use highest latency** to report
the longest delay instead, so video matches the slowest selected device.
For example, a 10 ms speaker and a 200 ms headset give a 10-200 ms range;
with this option on, apps are told 200 ms. Audio on the faster device still
plays earlier: this option does not add audio delay.

Each output can follow the desk's compensation switch, always report, or
never report. Its configured output delay is included when it reports.

## Browser and server

The server runs the mix; the browser displays and controls it. Closing a
browser does not stop processing. Multiple browsers can use the same server.

See [Running livemix](running) for startup and access settings.
