id: introduction
title: Welcome to livemix
kind: tutorial
version: 0.0.0

livemix is a mixing desk for PipeWire, the sound system your desktop already
uses. Audio comes in from your applications and devices, you mix it, and it goes
back out.

![The four channels, the main bus, and the output they leave by](signal-path.svg)

A desk is made of three things, and you already have one of each:

- A **channel** is where sound arrives. You start with `Ch 1` to `Ch 4`, each
  with its own colour, fader, mute and solo.
- A **bus** adds channels together into one mix. `main` is the bus that every
  channel is already feeding.
- An **output** is where a finished mix leaves for the rest of the machine.
  `main out` is the one you can hear.

## Connect something

Nothing is wired to the outside world yet. Open the **Graph** window from the
toolbar. Sources are listed down the left and destinations across the top, and
you connect two of them by pressing the cell where they meet. Anything playing
on this machine can be patched into a channel there.

## Change the desk

Press the pencil on the mixer's titlebar to unlock it. While it is unlocked you
can add channels, buses and DCAs, rename them, and choose which ones this view
shows. Lock it again and you are back to faders and nothing else, which is what
you want with a mix running.

The three-dot **menu** button on a strip holds everything about what that strip
*is*, rather than how you are mixing it right now: its name, its colours, where
it sends, what feeds it, and where its meter reads from.

## Where to go next

- The **toolbar** opens every window livemix has.
- **Settings** covers the meters, solo, the graph clock, and the address livemix
  listens on.
- **Tracks** records any point on any strip and plays it back in at the same
  point.

Closing the browser changes nothing. The desk lives in the server, and this page
is only a window onto it.
