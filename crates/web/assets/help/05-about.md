id: about
title: About livemix
kind: reference
version: 0.0.0

livemix is a low-latency mixer for [PipeWire], the sound system your desktop
already runs on. It joins that system as one more participant and puts a mixing
desk over the whole of it.

It is a mixer rather than a patchbay. Audio arrives on **input ports**, is added
together into **buses**, and leaves through **output ports**, and each of those
stages has a fader, a meter and a chain of effects. livemix remembers what it
was connected to, so a device you unplug and plug back in comes back to the same
strip.

## How it is put together

livemix is one program. The mixing, the settings it remembers and the page you
are reading all come out of the same process. The page runs in a browser and
talks to the mixer over the address on the **Running livemix** page. That is why
closing the window does not stop the mix, and why the same desk can be open on a
phone and a laptop at once.

Nothing is sent anywhere. The mixer, its settings and its recordings are all on
this machine. There is no account and nothing to sign in to.

[PipeWire]: https://pipewire.org
