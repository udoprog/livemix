id: introduction
title: Welcome to livemix
kind: tutorial
version: 0.0.0

livemix is a mixing desk for PipeWire. Everything you hear passes through the
same three things, and the desk it started with already has one of each.

![The four channels, the main bus, and the output they leave by](signal-path.svg)

**Channels** are where sound arrives — `Ch 1` to `Ch 4`, each with its own
colour, fader, mute and solo. **Buses** sum whatever is sent to them; `main` is
the one every channel is already sending to. **Outputs** are where the mix
leaves for; `main out` is what the rest of the machine can hear.

## Wiring it up

Nothing is connected to the outside world yet. Open the **Graph** window from
the status bar at the top: inputs are listed on the left and outputs on the
right, and a link is one press in the grid between them. Anything already
playing on this machine can be patched into a channel there.

## Making the desk your own

Press the pencil on the mixer's titlebar to unlock it. While it is unlocked you
can add channels, buses and DCAs, rename them, and say which of them this view
shows. Lock it again and the mixer is faders and nothing else — which is what
you want with a mix running.

Everything a strip *is*, as opposed to how it is being mixed right now, lives
behind the `⋯` button on the strip itself: its name and colours, where it sends,
what feeds it, and where its meter is taken from.

## Where to go next

- The **status bar** opens every window livemix has, each with its own icon.
- **Settings** holds the meters, the solo mode, the graph clock and where
  livemix listens.
- **Tracks** records what arrives at any point on any strip, and plays it back
  in at the same point.

Nothing here is lost when you close the browser: the desk lives in the server,
and this page is only a way of looking at it.
