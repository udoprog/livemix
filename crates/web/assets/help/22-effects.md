id: effects
title: Effects
kind: reference
version: 0.0.0

Every port and every bus has a **chain**: the effects running on it, in the
order the signal reaches them.

Here is one, on a channel that only exists on this page. Drag a slot to reorder
it, press one to open it, or bypass one with its power button.

```livemix
effects
```

## Which side of the fader

A chain is a single run in signal order, with the fader in the middle. An effect
goes either **before the fader** or **after** it, and that is the only thing its
position decides. Dragging a slot across the fader moves it to the other side.

An effect can be **bypassed** instead of removed. It keeps its settings and its
place, and the signal passes it by.

## Opening one

Press a slot to open it. Inside are its parameters and, where the effect has
one, a picture of what those parameters add up to. This is the compressor from
the chain above:

```livemix
compressor
```

The curve maps input level to output level. The straight part is where the
compressor is doing nothing and the bend is the threshold. Moving the ratio or
the threshold moves the shape.

## What a detector listens to

The effects that watch a level rather than only shaping one, meaning the
compressor, the expander and the gate, have a **detector**. What it hears is not
always what the effect is processing.

By default it hears **its own input**, the signal the effect is sitting in.
**Key from** points it at another strip, which is how one channel is made to
duck under another. **Tapped at** says where on that other strip it listens, in
the same terms as any other tap.

A detector is a destination on the routing matrix, so a key can be made there
too. See [The mixer](mixer).

## Outputs

Some effects produce one signal and some several. Where there are several, two
separate questions get asked:

- **Chain carries** is the output the rest of the strip reads. It reaches the
  fader and everything after it.
- A **tap** sends an output to a port of its own, whether or not the chain
  carries it. A detector's sidechain, or the wet half of a reverb, goes
  somewhere else this way without disturbing the strip it was made on.

Each output is metered where it is drawn, so what it produces can be read before
anything is wired to it. On the routing matrix an effect's outputs stand as
sources, which is where a tap is made.
