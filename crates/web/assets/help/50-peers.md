id: peers
title: Peers
kind: reference
version: 0.0.0

Two livemix instances can be joined, so that one carries signal to the other. A
joined machine shows up in the routing matrix as a device with ports on it, and
you wire it exactly as you wire anything else.

## Making one

You set a link up from **one** side. On the machine you want to reach, open
**Settings**, then **Network**, and copy its key. On this one, add a peer: its
address, that key, and optionally a name for it here.

The address is host and port, the same thing that machine's **Address** page is
about. Set a fixed port there first: a port livemix was given by the operating
system is a different number every time it starts, so a peer written against one
would break on the next restart.

Once the link is up, both ends are equal. The only difference is that the side
that dialled is the side that retries.

## What the key is, and is not

The key stops the wrong mixer joining by accident, and stops a stray process on
the network feeding you signal.

It does **not** make the link private. It travels in the clear, and so does
everything after it, so anything watching the network can read what crosses a
link. livemix is built for a local network you trust, such as a stage, a studio
or a rack, and not for the open internet.

Each machine has one key, generated the first time livemix runs. Give it to
whoever is joining you and keep it off anything public.

## What a link says about itself

Everywhere a peer is named, it says where it stands in the same four words:

- **Connecting.** Trying, and it may yet work.
- **Connected.** Up, and both ends agree what they speak.
- **Not reachable.** Nothing answered. The far end is off or the network is out.
  It comes back on its own.
- **Refused.** The far end answered and turned this one away, because the key is
  wrong or the builds are too different to speak the same protocol. This one
  will *not* come right by waiting, which is why it is a different word.

A link that goes down takes nothing with it. Whatever you routed across it stays
routed and is drawn as unavailable, for the same reason a rule naming an
unplugged device stays a rule: what is stored is the name, not the connection. A
network hiccup must not quietly unpatch a desk.

## Wiring one

A joined machine is a device in the **routing matrix**, wired with the same
ticks as an audio interface. It has a port for each MIDI channel on the desk at
the far end, named the way that desk names it.

The ports are drawn from your side. What that machine *sends* is a source, so it
appears where your inputs are patched from; what it will *accept* is a
destination, so it appears where your outputs are patched to. Either is one
tick.

Nothing is set up at the other end. A machine offers the ports it has and waits
to see what somebody wires to them, the same way a keyboard does.

Audio channels are offered too, on one condition: both machines must run at the
same sample rate. There is no resampler on a link, and audio taken at one rate
and played at another is the same audio slightly flat and slowly falling behind.
So a channel at a rate this machine is not running is not drawn at all, which is
easier to act on than a port that is drawn and sounds wrong.

The wire is stored as a rule, like every other patch, so it comes back when the
peer does and survives a restart of either machine.

## Audio, and what a link cannot fix

Two machines keep time by two crystals and neither corrects the other, so audio
across a link drifts. One produces blocks slightly faster than the other plays
them, and sooner or later a block has to give.

livemix lets it give, and says so. A block is dropped or a block is missing, and
it shows up in the health reading like any other dropout. livemix does **not**
repeat the previous block to cover the gap: that would be audio the far machine
never sent, and it would sound like the music rather than like a fault.

How often this happens depends on how far apart the two clocks are, which is a
property of the machines rather than of livemix. On a link you monitor through,
wire both machines to the same clock if you can.

## A machine that only carries

**Settings**, then **Address**, then **Carry to another mixer** makes this
machine a satellite. It opens on the wiring rather than on a mixer, because a
machine whose job is to carry what is plugged into it has no mix of its own to
make.

It is the same server either way. Nothing is turned off and the toolbar still
opens a mixer if you want one; only what you are shown first changes. Like the
address on the same page, it takes effect when livemix restarts.

## The slow path and the fast one

By default a link runs over the same connection your browser uses, which is
reliable rather than fast. A packet lost anywhere holds up everything behind it,
so the delay is set by the network's worst moment rather than its usual one.
That is fine for MIDI. It is not a monitoring path.

**Enable UDP**, on the Network page, adds a second route. Signal then goes
straight to this machine, which is faster and can lose the odd block. That is
the right trade for something you are listening to: a lost block is a gap,
rather than everything behind it waiting.

You switch it on where datagrams *arrive*, since that is the machine whose
firewall has to be opened, and the page shows the port to open. A peer cannot
ask for it remotely, and only peers already joined with your key can send
anything at all.

If nothing arrives, whether because no firewall rule was opened or because the
network drops them, the link falls back to the ordinary path on its own and
stops showing **Datagrams** beside the peer. It keeps working throughout; only
the speed changes.

**Wait for late blocks**, beside it, is the other half of that trade. Datagrams
can arrive out of order, and a block that took a different way round has arrived
perfectly well, just late. Waiting puts it back in place; not waiting throws it
away.

Waiting costs that delay whether or not the block turns up. None is right on a
single switch, where nothing reorders; a little is right across a building. It
is offered only where datagrams are, since nothing arrives out of order on the
ordinary path.
