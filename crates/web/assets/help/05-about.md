id: about
title: About livemix
kind: reference
version: 0.0.0

livemix is a low-latency mixer for [PipeWire]. It sits in the audio graph the
rest of your desktop is already using, and gives you a mixing desk over it: a
fader, a meter and a chain of effects on everything going in and everything
coming out.

It is a *mixer* rather than a patchbay: audio arrives on **input ports**, is
summed into **buses**, and leaves through **output ports**, with a fader, a
meter and a chain of effects at each stage. What livemix is connected to in the
wider PipeWire graph is remembered, so a device that is unplugged and plugged
back in comes back to the same strip.

## What it is made of

Everything is one program: the mixing itself, the settings it remembers, and
this surface. The surface runs in a browser and talks to the mixer over the
address on the **Running livemix** page — which is why closing the window does
not stop the mix, and why the same desk can be open on a phone and a laptop at
once.

Nothing is sent anywhere. The mixer, its settings and its recordings are on this
machine, and there is no account, no service and nothing to sign in to.

[PipeWire]: https://pipewire.org
