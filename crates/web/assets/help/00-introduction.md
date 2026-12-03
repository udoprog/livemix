id: introduction
title: Welcome to livemix
kind: tutorial
version: 0.0.0

livemix is a local audio and MIDI mixer that you control from your browser. It
routes sound between microphones, instruments, desktop applications, speakers
and headphones.

Audio moves left to right in three stages: **input channels** adjust individual
sources, **buses** combine them into mixes, and **outputs** send each mix to
speakers, headphones or another application. Each one appears on screen as a
vertical **strip** with its own volume fader and controls.

```livemix
signal-path
```

A new mixer starts with four input channels (**Ch 1** to **Ch 4**) feeding the
**main** bus, which feeds **main out**. Connect a source and an output device to
hear sound.

## Connect your first source

1. Open **Routing** from the windows menu, the button with three lines in the
   toolbar.

   ![The windows menu, with Routing under its Routing heading](intro-windows-menu.webp)

2. Find your microphone, instrument or application in the **From** rows.
3. Find **Ch 1** in the **To** columns and click where the two meet. A link
   icon shows the connection.
4. Connect the **main** output row to your speakers or headphones in the same
   way.

   ![Routing with a microphone on Ch 1, a guitar on Ch 2 and main out on the speakers](intro-routing.webp)

5. Go back to the mixer. The strip's meter moves when sound arrives. Drag Ch 1's
   fader to set its volume. **Mute** (**M**) silences it; **Solo** (**S**)
   isolates it on your monitor output once you designate one in output settings.

Use the filters above the matrix if a source or destination is hidden. **Int**
shows the mixer's own strips and **Ext** your devices and applications.

livemix remembers each connection as a rule, so it comes back when the device
is plugged in again or the application restarts.

## Configure the mixer

Right-click a strip's name to open its menu. The buttons along the top prepare
(arm) the strip for recording, open its settings, show its stored settings, hide
it and remove it. Below them are shortcuts to its connections and effects.

![The menu of an input strip](intro-strip-menu.webp)

Choose the gear for its **Settings**. Give the strip a name you will recognise
on stage, such as **Vocal**, pick a colour with the dot beside the name, and set
**Audio** to **Mono** for a single microphone or **Stereo** for a pair.

![The settings of an input strip, renamed Vocal and set to Mono](intro-strip-settings.webp)

The new name shows on the strip, in Routing and in your desktop's sound
settings.

![The mixer with Vocal and Guitar playing into the main bus](intro-mixer.webp)

Unlock the mixer with the pencil button to add, remove or hide strips.
Lock it again when you finish arranging it.

## Find more help

- [Concepts](concepts): signal flow and mixer terminology.
- [The mixer](mixer): sends, DCAs, solo and tap points.
- [Tracks](tracks): record, edit and play back audio or MIDI.
- [Running livemix](running): startup, storage and network access.

Closing the browser leaves audio processing running. Mixer changes are saved
automatically.
