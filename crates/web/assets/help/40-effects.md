id: effects
title: Effects
kind: reference
version: 0.0.0

An effect changes the signal on its way through a strip: a compressor evens it
out, an equaliser reshapes its tone, and so on. Every channel and every bus has
a **chain**: the effects running on it, in the order the signal reaches them.

Here is one, on a channel that only exists on this page. Drag a slot to reorder
it, press one to open it, or bypass one with its power button.

```livemix
effects
```

## Which side of the fader

A chain is a single run in signal order, with the fader sitting in the middle
of it. An effect goes either **before the fader** or **after** it, and that is
the only thing its position on the chain decides. Dragging a slot across the
fader moves it to the other side.

An effect can be **bypassed** instead of removed. It keeps its settings and its
place in the chain, and the signal simply passes it by until it is switched
back on.

## Opening one

Press a slot to open it. Inside are its parameters and, where the effect has
one, a picture of what those parameters add up to. This is the compressor from
the chain above:

```livemix
compressor
```

The curve maps input level to output level. The straight part is where the
compressor is doing nothing at all, and the bend is the threshold where it
starts working. Moving the ratio or the threshold reshapes the curve to match.

## What a detector listens to

Some effects watch a level rather than only shaping one - the compressor, the
expander and the gate all work this way. Each of these has a **detector**, and
what it hears is not always the same signal the effect is processing.

By default a detector hears **its own input**, the same signal the effect is
sitting on. **Key from** points it at another strip instead, which is how one
channel is made to duck under another, and **Tapped at** says exactly where on
that other strip it listens, in the same terms as any other meter tap.

A detector is a destination on the routing matrix, so a key can be made there
too. See [The mixer](mixer).

## Outputs

Some effects produce one signal, and some produce several. Where there are
several, two separate questions get asked:

- **Chain carries** decides which output the rest of the strip reads. It is the
  one that reaches the fader and everything after it.
- A **tap** sends an output to a port of its own, whether or not the chain
  carries it. A detector's sidechain, or the wet half of a reverb, can be sent
  somewhere else this way without disturbing the strip the effect lives on.

Each output is metered right where it is drawn, so what it produces can be read
before anything is wired to it. On the routing matrix an effect's outputs stand
as sources of their own, which is where a tap is made.

