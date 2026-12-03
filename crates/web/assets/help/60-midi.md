id: midi
title: MIDI
kind: reference
version: 0.0.0

MIDI has two uses in livemix:

- **Musical signal:** route notes to instruments, record them and send them to
  devices.
- **Mixer control:** map hardware knobs, faders and buttons to mixer controls.

Both can come from local hardware or another machine through [Networking](peers).

## Connect an instrument

1. Open an input strip's settings and enable **MIDI support**.
2. In **Routing**, connect the keyboard's MIDI output to that input.
3. Send the input to a bus with a synthesizer, add a synthesizer to the input's
   own chain, or send it to a MIDI output feeding an external instrument.

Audio channels and MIDI support are independent. Choose **None** for audio
channels to make a MIDI-only port. The add menu's **MIDI** option creates this
configuration directly.

Enabling MIDI support displays a yellow MIDI meter on the strip right away,
even before any notes arrive. A channel with no audio channels shows no audio
bar.

An input channel's effects receive the notes it takes, so a synthesizer in that
chain plays them, as long as the channel also has audio channels to sound
through. Output channel effects receive audio only. A bus always hands its
chain the notes sent to it.

### Virtual keyboard

Play notes without any hardware:

1. Turn on **Virtual instrument** in **Settings > Audio**.
2. Pick a spare input, for example **Ch 3**. In its settings, name it **Keys**
   and turn on **MIDI**.
3. Click **FX** on the strip, then **+**, and add a **Synthesizer**.
4. In **Routing**, connect **Virtual Instrument** to **Keys**.
5. Open **Keyboard** from the windows menu and play.

![The Keyboard window](midi-keyboard.webp)

Use the mouse or the displayed typing keys to play. **Z/X** or the arrows
beside the octave name change octave. **Channel** selects MIDI channel 1 to 16; **Velocity** sets how hard notes are
struck. These notes reach every input connected to the virtual instrument.

### Meters and routing

The yellow MIDI meter shows message activity and velocity or controller value,
not audio loudness. Audio and MIDI meters can appear together.

```livemix
midi
```

The same readings appear beside channels in Routing:

```livemix
midi-channel
```

Connect audio endpoints to audio and MIDI endpoints to MIDI. A bus can carry
both. Multiple MIDI sources are merged in time order.

Muting or removing a route releases its active notes. If a note remains stuck,
use **MIDI panic** in the transport bar to stop notes and release sustain on all
destinations. Panic can also be mapped to hardware or added to a control surface.

## Inspect MIDI traffic

Choose **Watch in Traffic** from a strip or device menu. The **Traffic** window
shows incoming messages and the mappings they trigger.

**Listening to** lists controllers and watched channels. If it is empty,
connect a controller or watch a MIDI channel. Check that **Logging** is on:
turning it off stops collecting messages for all browsers.

- Select a source to filter the log.
- Stop watching a channel from its row; existing messages remain.
- **Clear log** removes collected messages.
- **Follow** scrolls with new messages. Scroll up to pause it.
- **Raw MIDI** displays Mackie Control traffic as MIDI bytes and message types.

Controller messages normally use the controller's protocol names. Unassigned
channels display raw MIDI. Watching a channel already read by a controller does
not duplicate its messages.

## Set up a hardware controller

1. Open **Controllers** and use **+** to create one.
2. Open its **Settings**, name it and choose **Raw MIDI** or **Mackie Control**.
3. Connect its control input to the hardware's MIDI output in Routing.
4. If the hardware supports motors or lights, enable **Feedback** and connect
   its feedback output to the hardware's MIDI input.

The controller owns these input and feedback ports. You can configure it before
the hardware is connected. Connections use the same matching rules as other
devices; see [Port matching](port-matching).

Leave feedback off for hardware that echoes received messages back as control
input, since that can create a feedback loop.

Removing a controller also removes its ports. Its mappings remain available
for reassignment to another controller.

## Learn a mapping

1. Right-click a mixer control.
2. Choose **Learn** under MIDI.
3. Move the hardware control you want to use.

The mixer control pulses while waiting. Learning times out after 30 seconds;
choose **Cancel** to stop sooner.

Faders, mute, trim, tap points, effect parameters and transport controls can all
be mapped. Learning accepts note and controller gestures, not timing clock or
active-sensing messages.

## Edit mappings

Open **Mappings** to inspect each trigger and target. Add a mapping manually
with **+**, or open an existing mapping's settings.

### Value mode

| Mode | Hardware behaviour |
| --- | --- |
| Position | Sends an absolute value, as a fader or bounded knob does. |
| Encoder (two's complement) | A step up sends 1; a step down sends 127. |
| Encoder (sign and magnitude) | A step up sends 1; a step down sends 65. |
| Encoder (offset by 64) | Values above 64 increase; values below 64 decrease. |
| Toggle | Each press changes on/off state; release is ignored. |
| Momentary | On while pressed, off when released. |

Learning defaults to Position. If an endless encoder (a knob that turns
continuously without stops) jumps straight to one end, select the encoding its
hardware uses.

### Takeover and range

**Takeover** handles differences between a physical fader's position and the
mixer value:

- **Jump to hardware position:** apply the next hardware value immediately.
- **Wait until positions match:** ignore movement until it crosses the current
  mixer value.
- **Move gradually toward hardware position:** close the difference as the
  hardware moves.

Use **Minimum**, **Maximum** and **Inverted** to restrict or reverse the mapped
range. You can also right-click the mixer control and choose **Edit range**,
then scroll to resize its range or drag to move it.

Disable a mapping to keep its settings without applying incoming messages.
Removing it leaves the mixer value unchanged.

## Share a controller

Enable **Sharing** in the controller's settings to offer it to connected peers.
On another machine, find it under **Shared by other machines** and enable
listening. It can then be mapped like a local controller.

Sharing a controller preserves its identity for mappings. Routing an
instrument's MIDI to a peer carries musical events instead.

Several machines can listen to one controller. Only one can **Drive** its
feedback at a time, so motorised faders do not receive conflicting positions.
The first machine to request feedback holds it until it releases it or
disconnects. A shared controller remains listed as unavailable while its peer
is offline.
