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
position decides. Drag a slot across the fader to change sides.

An effect can be **bypassed** instead of removed. It keeps its settings and its
place, and the signal passes it by, which is the difference between turning
something off and deciding you do not want it.

## Opening one

Press a slot to open it. You get its parameters and, where the effect has one, a
picture of what those parameters add up to. This is the compressor from the
chain above:

```livemix
compressor
```

The curve maps input level to output level. The straight part is where the
compressor is doing nothing and the bend is the threshold. Move the ratio or the
threshold and the shape follows.

## What a detector listens to

Effects that watch a level rather than only shaping one, meaning the compressor,
the expander and the gate, have a **detector**. What it hears is not always what
the effect is processing.

By default it hears **its own input**, the signal the effect is sitting in.
**Key from** points it at another strip instead, which is how you make one
channel duck under another. **Tapped at** says where on that other strip it
listens, in the same terms as any other tap.

A detector is a destination on the routing matrix, so you can make a key there
too. See [The mixer](mixer).

## Outputs

Some effects produce one signal and some several. Where there are several, two
separate questions get asked:

- **Chain carries** is the output the rest of the strip reads. It is what
  reaches the fader and everything after it.
- A **tap** sends an output to a port of its own, whether or not the chain
  carries it. That is how you get a detector's sidechain, or the wet half of a
  reverb, out somewhere else without disturbing the strip it was made on.

Each output is metered where it is drawn, so you can read what it is producing
before anything is wired to it. On the routing matrix an effect's outputs appear
as sources, which is where you make a tap.
