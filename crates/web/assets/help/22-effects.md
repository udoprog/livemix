id: effects
title: Effects
kind: reference
version: 0.0.0

Every port and every bus carries a **chain**: the effects running on it, in the
order the signal reaches them.

## Where an effect sits

A chain is one run in signal order, and the fader stands in the middle of it. An
effect is inserted either **before the fader** or **after** it, and that is the
only thing its place in the chain decides. Drag a slot to reorder it, or across
the fader to change which side it runs on.

An effect can be **bypassed** without being taken out. A bypassed effect keeps
its settings and its place, and the signal passes it by, which is the difference
between turning something off and deciding you do not want it.

## What a detector listens to

The effects that watch a level rather than only shaping one - a compressor, an
expander, a gate - have a **detector**, and what the detector hears is not
always what the effect is processing.

By default it hears **its own input**: the signal the effect is standing in.
**Key from** points it at another strip instead, which is how one channel is
made to duck under another. **Tapped at** says where on that source strip it
listens, in the same terms as any other tap - relative to that strip's fader and
to the effects on that side of it.

A detector is a destination on the routing matrix, so a key can also be made
there. See [The mixer](mixer).

## Outputs

An effect makes one thing or several. Where it makes several, two questions are
asked separately and it is worth keeping them apart:

- **Chain carries** is which output the rest of the strip reads. The chain
  carries on with that one, and it is the signal that reaches the fader and
  everything after it.
- A **tap** delivers an output to a port of its own, whether or not the chain
  carries it. That is how a detector's sidechain signal, or the wet half of an
  effect, is sent somewhere without disturbing the strip it was made on.

Each output is metered where it is drawn, so what an output is producing can be
read whether or not anything is wired to it yet. On the routing matrix an
effect's outputs stand as sources, which is where a tap is made.
