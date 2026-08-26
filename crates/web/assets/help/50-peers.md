id: peers
title: Peers
kind: reference
version: 0.0.0

Two livemix instances can be joined, so that one can carry signal to the other.
This page is about making the link; what crosses it is a later question.

## Making one

A link is set up from **one** side. On the machine you want to reach, open
**Settings → Peers** and copy its key. On this one, add a peer: its address, the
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
