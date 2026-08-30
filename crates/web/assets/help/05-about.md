id: about
title: About livemix
kind: reference
version: 0.0.0

livemix is a low-latency mixer for [PipeWire], the sound system the desktop
already runs on. It joins that system as one more participant and puts a mixing
desk over the whole of it.

It is a mixer rather than a patchbay. Audio arrives on **input ports**, is added
together into **buses**, and leaves through **output ports**. Each stage has a
fader, a meter and a chain of effects. What livemix is connected to is
remembered, so a device that is unplugged and plugged back in returns to the
same strip.

## How it is put together

livemix is one program. The mixing, the stored settings and this page all come
out of the same process. The page runs in a browser and talks to the mixer over
the address on the **Running livemix** page. Closing the window does not stop
the mix, and the same desk can be open on a phone and a laptop at once.

Nothing is sent anywhere. The mixer, its settings and its recordings stay on
this machine. There is no account and nothing to sign in to.

[PipeWire]: https://pipewire.org
