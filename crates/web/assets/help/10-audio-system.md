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

Each input strip appears in PipeWire as a recording stream, and each output
strip as a playback stream, named after the strip. These streams stay active for
as long as livemix runs, and renaming a strip renames its stream. An input strip
only counts as actively recording (for example, in your desktop's microphone
indicator) while something is connected to it.

Your desktop's sound settings list these streams under livemix. Their volume
slider stays linked to the strip's fader, and muting the stream mutes the strip.
They cannot be moved to another device there; change what they connect to in
**Routing** instead.

**Virtual device** is on for new strips. A strip with it on shows up as a
selectable audio device in your desktop and apps instead of as a stream. Turn
it off in the strip's settings to get the stream described above.

## Applications picked up by a connection

When a routing connection picks up an application such as a browser or music
player, livemix handles it differently depending on whether the strip has
**Virtual device** enabled:

- **Virtual device on (default):** livemix points the application at the strip
  so it plays only to the strip, not also to your default speakers. If nothing
  completes that connection within a few seconds, livemix links it directly.
- **Virtual device off:** livemix links the application directly alongside any
  existing output, so it may also keep playing to your default device.

If you later move the application somewhere else (for example, in your desktop's
sound settings), the strip's **Apps** setting decides what happens:

- **Suggest:** keeps your manual move until the application restarts or the
  connection changes.
- **Enforce:** points the application back to the strip automatically.
- **Link directly:** connects the application directly without redirecting it,
  so it may also keep playing to your default device.

Disconnecting the strip, or turning the connection off, points the application
back to your default device.

When a matched application is also playing somewhere else, **Rules** notes it
under the connection and suggests how to stop the duplicate output (usually by
turning on **Virtual device** for the strip).

To make a strip the only destination for a matched source, turn on **exclusive**
using the lock icon beside it in **Rules**. livemix then redirects matching
applications to the strip (as with **Enforce**) and removes every other
connection on what the rule matches—including connections made by other apps, such as
another program recording from the same microphone. Your desktop may recreate
those connections when devices come and go; livemix removes them again each
time, though the other app may hear a brief blip. Turning off **exclusive** does
not restore connections that were removed.

## Make a channel selectable by applications

Every input and output strip is a **Virtual device** unless you turn **Virtual
device** off in its settings. Applications can select it by name in their own
device lists, and your desktop can use it as the default device. Where an
application sends or records sound is then controlled by that application and
your desktop's sound settings, just like any hardware device.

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

Audio devices take different amounts of time to turn digital audio into sound—a
Bluetooth headset can lag by 200 ms while wired speakers lag by 10 ms.
**Settings > Latency** controls the delay livemix reports to apps so video stays
in sync with sound, and lets you delay faster outputs to match slower ones.
Changes apply immediately without stopping playback.

Under **Devices used for compensation**, select the connected devices you want
apps to stay in sync with. Turning a device off here does not disconnect it or
change its volume. The choice is remembered by device name when it reconnects,
and only devices reached by an input contribute to that input's reported delay.

The **power button** at the end of a device's row enables or disables it. A
disabled device never counts toward latency compensation even if its switch is
on, while preserving that switch's state for later. Use this to exclude devices
you never want to follow, such as a monitor's built-in HDMI speakers. Newly seen
devices start enabled.

The tray icon's menu and the mixer's configuration strip list every enabled
device (the tray shows a checkmark when its switch is on). Toggling a device in
either place flips the same switch as in Settings. Disabled devices are hidden.

With several selected devices, the reported delay is a range, and PipeWire uses
its midpoint for playback timing. Enable **Use highest latency** to report the
longest delay instead so video matches the slowest selected device. For example,
a 10 ms speaker and a 200 ms headset produce a 10–200 ms range; with this option
on, apps are told 200 ms. Audio on the faster speaker still plays earlier unless
you turn on **Automatic output delay** for its output.

Turn on automatic delay using the **clock toggle** beside an output in the
Latency list, or **Automatic output delay** in that output's settings. Each
delayed device needs its own output strip, because one output connected to
several devices cannot delay them independently. An output whose device latency
is unknown waits until PipeWire reports a value.

The calculated extra delay appears beside the output's name. The manual delay
field stays editable while automatic mode is on, and any manual delay adds on
top of it (for example, 190 ms automatic plus 25 ms manual equals
215 ms total). Turning off automatic mode, **Latency compensation**, or **Use
highest latency** removes only the automatic part.

Automatic mode compares the upper ends of each device's reported range. A device
with 10–20 ms latency receives 180 ms of delay to match a 200 ms reference,
giving 190–200 ms; a fixed delay cannot remove uncertainty inside a range. The
reference includes selected devices on reporting outputs, without feeding manual
or automatic output delays back into itself. Total delay is capped at 2000 ms,
changes crossfade smoothly during playback, and the setting is saved with the
output.

Each output can follow the desk's compensation switch, always report, or
never report. Its configured output delay is included when it reports.

## Browser and server

The server runs the mix; the browser displays and controls it. Closing a
browser does not stop processing. Multiple browsers can use the same server.

See [Running livemix](running) for startup and access settings.
