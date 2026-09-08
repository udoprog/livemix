id: concepts
title: Concepts and vocabulary
kind: reference
version: 0.0.0

## Channels, buses and routes

| Term | Meaning |
| --- | --- |
| Input | A port receiving audio or MIDI from a device or application. |
| Output | A port sending audio or MIDI to a device or application. |
| Strip | The mixer controls for an input, output, bus, send or DCA. |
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

- **Fader:** adjusts level. **Trim** adjusts an input before its processing.
- **Mute:** silences the post-fader signal.
- **Solo:** selects audio for listening while normal processing and recording
  continue.
- **DCA:** controls the level, mute and solo of assigned strips without
  carrying audio. Its gain multiplies their gains; their fader positions stay
  unchanged.
- **Plugin:** an effect or sound source. A strip's **chain** lists its plugins
  in processing order. See [Effects](effects).
- **Tap point:** a position in the signal path used for metering, routing,
  recording or listening.

## Devices and connection rules

The audio system publishes devices and application streams as **nodes**, with
**ports** for their audio channels or MIDI endpoints.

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
