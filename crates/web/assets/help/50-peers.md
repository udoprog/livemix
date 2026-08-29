id: peers
title: Peers
kind: reference
version: 0.0.0

Two livemix instances can be joined, so that one can carry signal to the other.
A joined machine appears in the routing matrix as a device with ports on it, and
you wire it exactly as you wire anything else out there.

## Making one

A link is set up from **one** side. On the machine you want to reach, open
**Settings → Network** and copy its key. On this one, add a peer: its address, the
key you copied, and optionally what you want to call it here.

The address is the same thing that machine's own **Address** page is about, read
from the outside — host and port. It is worth setting a fixed port there first,
because a port livemix was given by the operating system is a different number
every time it starts, and a peer written against one would stop working on the
next restart.

Once it is up, both ends are equal. Which one typed the address is not something
anything else can see: the only difference is that the side that dialled is the
side that retries.

## What the key is, and is not

It stops the wrong mixer joining by accident, and it stops a stray process on
the network feeding you signal.

It does **not** make the link private. It travels in the clear, and so does
everything after it, so anything that can watch the network can read what
crosses a link. livemix is built for a local network you trust — a stage, a
studio, a rack — and not for the open internet. A credential trusted for more
than it is worth is worse than none.

Each machine has one key, and it is generated the first time livemix runs. Give
it to whoever is joining you; keep it off anything public.

## What a link says about itself

Every place a peer is named says where it stands, in the same four words:

**Connecting** — trying, and it may yet work.

**Connected** — up, and both ends have agreed what they speak.

**Not reachable** — nothing answered. The far end is switched off, or the
network is out. It comes back on its own, and there is nothing to do about it.

**Refused** — the far end answered and turned this one away: the key is wrong,
or the two are different enough builds that they do not speak the same
protocol. This one will *not* come right by waiting, which is exactly why it is
a different word from the one above it.

A link that goes down takes nothing with it. Whatever you have routed across it
stays routed, drawn as unavailable, for the same reason a rule naming an
unplugged device stays a rule: what is stored is the name, not the connection.
A network hiccup must not quietly unpatch a desk.

## Wiring one

A joined machine is a device in the **routing matrix** — the same window an audio
interface is wired from, and the same ticks. It has a port for each MIDI channel
on the desk at the far end, named the way that desk names it.

The ports are drawn from your side, which is the side doing the wiring. What
that machine *sends* is a source, so it appears where your inputs are patched
from; what it will *accept* is a destination, so it appears where your outputs
are patched to. Wiring either is one tick.

Nothing is set up at the other end. A machine offers the ports it has and waits
to see what somebody wires to them, the same way a keyboard does.

Audio channels are offered too, with one condition: both machines have to be
running at the same sample rate. There is no resampler on a link, and audio taken
at one rate and played at another is the same audio slightly flat and slowly
falling behind — so a channel at a rate this machine is not running is simply not
drawn, which is easier to act on than a port that is drawn and sounds wrong.

The wire is stored as a rule, like every other patch, so it comes back when the
peer does and it survives a restart of either machine.

## Audio, and what a link cannot fix

Two machines keep time by two crystals and neither is correcting the other, so
audio across a link drifts: one produces blocks a shade faster than the other
plays them, and sooner or later a block has to give.

livemix lets it give, and says so. One end runs ahead and a block is dropped;
the other runs ahead and a block is missing, which shows up in the health
reading like any other dropout. It does **not** repeat the previous block to
cover the gap — that would be audio the far machine never sent, and it would
sound like the music rather than like a fault.

How often depends on how far apart the two clocks are, which is a property of the
machines and not of livemix. On a link you are monitoring through, wire the
machines to the same clock if you can.

## A machine that only carries

**Settings → Address → Carry to another mixer** makes this machine a satellite:
it opens on the wiring rather than on a mixer, because a machine whose job is to
carry what is plugged into it has no mix of its own to make.

It is the same server either way. Nothing is turned off and the toolbar still
opens a mixer if you want one — what changes is what you are shown first. Like
the address on the same page, it takes effect when livemix restarts.

## The slow path and the fast one

By default a link runs over the same connection the browser uses, which is
reliable rather than fast: a packet lost anywhere holds up everything behind it,
so the delay is set by the network's worst moment and not by its usual one. That
is comfortably fine for MIDI, and it is not a monitoring path.

**Enable UDP**, on the Network page, opens a second door. Signal then goes
straight to this machine instead, which is faster and which can lose the odd
block — that is the trade, and it is the right way round for something you are
listening to: a lost block is a gap rather than everything behind it waiting.

It is switched on where datagrams *arrive*, because that is the machine whose
firewall has to be opened, and the page shows the port to open. A peer cannot
ask for it remotely, and only peers already joined with your key can send
anything at all.

If nothing arrives — a rule nobody opened, a network that drops them — the link
goes back to the ordinary path on its own and stops showing **Datagrams** beside
the peer. It keeps working the whole time; what changes is only how fast.

**Wait for late blocks**, beside it, is the other half of that trade. Datagrams
can arrive in a different order from the one they were sent in, and a block that
took a different way round has arrived perfectly well — it is just late. Waiting
puts it back in place; not waiting throws it away.

Waiting costs that much delay whether or not the block turns up. None is right on
one switch, where nothing reorders; a little is right across a building. It is
offered only where datagrams are, because nothing arrives out of order on the
ordinary path.
