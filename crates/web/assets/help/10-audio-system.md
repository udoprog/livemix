id: audio-system
title: livemix and PipeWire
kind: reference
version: 0.0.0

livemix does not talk to your sound card, your microphone or another
application directly. Everything it plugs into goes through [PipeWire], the
program your desktop already runs to move audio and MIDI between everything
else on the machine. livemix is one more thing plugged into that system - a
mixing desk sitting in the middle of it, rather than a replacement for it.

[PipeWire]: https://pipewire.org

## The graph

PipeWire keeps a live diagram of everything currently plugged in: every
microphone, every speaker, every application that is playing or listening,
and every wire between them. That diagram is called the **graph**, and it
changes on its own as things are plugged in, unplugged, opened and closed.

livemix's own channels and outputs are entries in that same graph, sitting
right beside your microphone and your browser. Anything else on the machine
can be wired into livemix, and livemix can be wired into anything else,
using the graph PipeWire already keeps - nothing here is special to livemix.

## Plugging things in

The **Graph** window is where that wiring happens: sources are listed down
the left, destinations across the top, and a press where they meet connects
them. This is the same information PipeWire itself has; livemix is only
drawing it as a grid instead of leaving it as a diagram.

A wire made this way is not a fact about one particular device, it is a
standing instruction: whenever something matching this appears, connect it
here. That is what lets a microphone be unplugged and plugged back in, or an
application be closed and reopened, and still land on the same channel every
time. See [Port matching](port-matching) for exactly how such an instruction
is written.

## livemix is a program, and this page is a window onto it

livemix keeps running as long as your desktop session does, whether or not a
browser happens to be looking at it. The page you are reading this on is a
window onto that running desk and nothing more: closing it does not stop the
mix, and the same desk can be open in more than one browser, or on more than
one device, at the same time.

Nothing about your mix, your recordings or your settings leaves this
machine. There is no account, and nothing is sent anywhere else for livemix
to work.
