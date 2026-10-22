id: audio-system
title: livemix and PipeWire
kind: reference
version: 0.0.0

On Linux, livemix uses PipeWire to connect to audio devices and applications.
Select the audio backend in **Settings > Audio**.

## Devices and the graph

PipeWire's **graph** contains devices, application streams and their
connections. Each device or stream is a **node** with one or more **ports**.

Connect applications and hardware to livemix in **Routing**: sources are
rows and destinations are columns. Click an intersection to connect it.

These connections are saved as matching rules, so they can return when a
device is reconnected or an application restarts.
See [Port matching](port-matching) to inspect or edit them.

Each input strip shows up in the system as one stream livemix records with,
and each output strip as one stream it plays with, named after the strip.
The streams are there for as long as livemix runs, whether or not anything
is connected to them, and renaming a strip renames its stream. An input
strip only counts as recording, for example in your desktop's microphone
indicator, while something is connected to it. Your
desktop's sound settings list these streams under livemix. They cannot be
moved to another device there; change where they go in **Routing** instead.
A stream's volume slider is its strip's fader, so moving either moves both,
and muting the stream mutes the strip.

A strip with **Virtual device** on shows up as that device instead.

## Applications picked up by a connection

When a connection picks up an application's own sound, such as a browser or
a music player, and the strip is a virtual device, livemix points the
application at the strip rather than connecting it alongside, so it plays to
the strip only and not also to your default device. If nothing connects it
there within a few seconds, livemix connects it itself. On a strip that is not
a virtual device, livemix connects the application itself, so it may also play
to your default device.

What happens when you move the application elsewhere, for example in your
desktop's sound settings, depends on the strip's **Apps** setting. With
**Suggest** your move stays until the application restarts or the connection
changes. With **Enforce** livemix points it back to the strip. With **Link
directly** livemix connects the application itself and never points it
anywhere, so it may also keep playing to your default device.

Disconnecting the strip, or turning the connection off, points the
application back at your default device.

When something a connection picks up is also connected somewhere else, for
example a music player that plays to the strip and to your default device,
**Rules** says so under the connection, with what would take it off there.
Usually that is turning on **Virtual device** for the strip.

To keep a strip as the only place something is connected, make its connection
**exclusive** with the lock beside it in **Rules**. livemix then points
matching applications at the strip, as with **Enforce**, and takes down every
other connection on what the connection matches, whoever made it, such as
another application recording from the same microphone. Your desktop's sound
system may make such a connection again when devices come and go, and livemix
takes it down again each time, so the other side can hear a short blip.
Making the connection not exclusive leaves the connections it took down
alone.

## Make a channel selectable by applications

Every input and output strip is a virtual device unless you turn **Virtual
device** off in its settings. Applications can then select it by name in their
device lists, and the system can use it as a default device. Where an
application sends its sound, or records from, is up to the application and
your desktop's sound settings, as with any other device.

A virtual device adds no latency.

An input strip published this way also has a monitor, like any other output
device, so a recorder such as OBS can record **Monitor of** the strip: what
applications play into it, before the strip's fader, mute or effects.

## Playback pausing when a device is turned off

PipeWire's session manager, WirePlumber, can pause media players when the
device they play to goes away. Since livemix counts as one device to it,
turning off any device livemix plays to, such as a pair of headphones, can
pause every player sending sound to livemix. livemix already handles a
device going away in its own mix, so turn this off by running this once in a
terminal:

    wpctl settings --save linking.pause-playback false

## Buffer size and sample rate

**Settings > Audio** shows the current graph clock and lets you request a
buffer size and sample rate.

Smaller buffers reduce latency but leave less time for processing. If audio
drops out, check **DSP health** and try a larger buffer.

**Extra safety buffer** gives the mix one more buffer of time before its
sound is due, so a heavy session cannot hold up the other applications'
audio. It adds one buffer of delay to everything that passes through
livemix. Try it if audio drops out with many effects or tracks and a larger
buffer is not enough.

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

The **power button** at the end of a device's row enables or disables it. A
disabled device never counts, even while its switch is on, and the switch keeps
its position for when the device is enabled again. Use it for a device you
never want to follow, such as a monitor's HDMI speakers. A device seen for the
first time is enabled.

The tray icon's menu and the mixer's configuration strip list every enabled
device, the tray with a checkmark where its switch is on. Choosing a device
in either place flips the same switch as in Settings. Disabled devices are not
listed.

With several selected devices, the reported delay is a range. PipeWire uses
its midpoint for playback timing. Enable **Use highest latency** to report
the longest delay instead, so video matches the slowest selected device.
For example, a 10 ms speaker and a 200 ms headset give a 10-200 ms range;
with this option on, apps are told 200 ms. Audio on the faster device still
plays earlier unless its output's **Automatic output delay** is on.

Use the **clock toggle** beside an output's delay in the Latency list, or
**Automatic output delay** in its output settings. Each delayed device needs
its own output; an output connected to several devices cannot delay them independently.
An output with unknown device latency also waits until latency is known.
The calculated extra delay is shown beside the output's name. The manual delay
field stays editable while automatic mode is on.
The manual delay adds on top of automatic compensation. For example, 190 ms of
automatic compensation and 25 ms of manual delay give 215 ms of output delay.
Turning off automatic mode, **Latency compensation**, or **Use highest latency**
removes only the automatic part.

Automatic mode compares the upper ends of the reported ranges. A device with
10-20 ms latency receives 180 ms of delay to match a 200 ms reference, giving
190-200 ms. A fixed delay cannot remove uncertainty inside that range. The
reference includes selected devices on reporting outputs. Neither manual nor
automatic output delays feed back into it. The total delay is limited
to 2000 ms. Changes crossfade during playback, and the setting is saved with
the output.

Each output can follow the desk's compensation switch, always report, or
never report. Its configured output delay is included when it reports.

## Browser and server

The server runs the mix; the browser displays and controls it. Closing a
browser does not stop processing. Multiple browsers can use the same server.

See [Running livemix](running) for startup and access settings.
