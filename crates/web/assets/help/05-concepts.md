id: concepts
title: Concepts and vocabulary
kind: reference
version: 0.0.0

livemix follows the layout of a mixing console: sources enter on **inputs**,
combine on **buses** and leave through **outputs**. This page defines the main
terms used across the mixer and manual.

## Channels, buses and routes

| Term | Meaning |
| --- | --- |
| Input | A port receiving audio or MIDI from a device or application. |
| Output | A port sending audio or MIDI to a device or application. |
| Strip | A vertical column of controls (fader, mute, solo, meter) for an input, output, bus, send or fader group (DCA). |
| Bus | Combines its incoming signals into a mix. |
| Send | A route from an input to a bus, with its own level and channel map. |
| Direct out | A route from an input straight to an output. |
| Bus output | A route from a bus to an output. |
| Channel map | Determines how source channels connect to destination channels. |

A source can feed several destinations. Separate sends let you build a
headphone mix with different levels from the main mix.
See [The mixer](mixer) for routing and controls.

The strip menu's **Feeds** view shows sources feeding that strip.
**Sends** shows its destinations.

## Levels and processing

- **Fader:** adjusts volume. **Trim** adjusts an input's volume before any
  effects run.
- **Mute:** silences the strip's output (after the fader).
- **Solo:** selects audio for listening on a monitor output while normal
  processing and recording continue.
- **DCA (Digitally Controlled Amplifier):** a group fader that adjusts the
  volume, mute and solo of assigned strips together without carrying audio. Its
  gain multiplies their gains while their individual fader positions stay
  unchanged.
- **Plugin:** an effect or sound source. A strip's **chain** lists its plugins
  in processing order. See [Effects](effects).
- **Tap point:** a position in a strip's signal path (such as before or after
  effects and the fader) used for metering, routing, recording or listening.

## Devices and connection rules

Your operating system's audio server (PipeWire on Linux, WASAPI on Windows)
publishes devices and application streams as **nodes**, with **ports** for
their audio channels or MIDI endpoints.

A **connection rule** matches their properties, such as a device name.
livemix uses it to restore connections when a device returns.
See [livemix and PipeWire](audio-system) and [Port matching](port-matching).

## MIDI and control surfaces

MIDI can carry musical notes through the mixer or operate mixer controls.

A **controller** receives hardware messages and uses **mappings** to connect
them to faders, switches or plugin parameters. See [MIDI](midi).

An on-screen [control surface](control-surfaces) gathers selected controls in a
custom grid. It does not require MIDI hardware.

## Sessions and recordings

A **session** saves window layouts, visible strips and control surfaces.
All sessions share mixer levels, routes and recordings.

A **track** records from a chosen channel and plays into a chosen destination.
A **take** is an editable audio or MIDI clip on that track. Several takes can
refer to one recording. See [Tracks](tracks).

## Peers

A **peer** is another livemix instance connected over the network. Peers can
exchange audio, MIDI and shared controllers. See [Networking](peers).
