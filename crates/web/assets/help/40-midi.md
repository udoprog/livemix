id: midi
title: MIDI
kind: reference
version: 0.0.0

livemix handles MIDI in two unrelated ways.

A **MIDI channel** is a channel of the desk carrying notes instead of audio. You
patch, route and meter it like any other. A **control surface** is hardware that
drives the mixer, such as a knob that moves a fader. It is not on the desk at
all.

Neither has to be plugged into this machine. See [Peers](peers).

## MIDI channels

Add one the way you add any channel; the button offers audio or MIDI. You get a
strip with no fader, no trim, no polarity and no effects, because none of those
mean anything to a message. A note is not a level.

Here is one channel of each kind, running. The audio strip is on the left.

```livemix
midi
```

A MIDI strip keeps its **mute**, which closes the path, and its **meter**, which
is yellow. The yellow bar says that something went past and roughly how hard,
not how loud the channel is. Velocity is how hard a key was struck, and a
controller message has no loudness at all.

The same two meters turn up wherever channels are named away from the mixer,
such as on the routing matrix:

```livemix
midi-channel
```

Routing works as it does for audio, with one exception: livemix will not draw a
cell between a MIDI channel and an audio one. Two MIDI sources feeding one
destination are *interleaved* by arrival time rather than summed.

### Notes that were started

A note-on is a latch, and only a note-off clears it. So livemix tracks what each
route has started, and finishes those notes when the path closes, whether by a
mute, a route unticked, or a channel deleted.

Without that, muting mid-chord would be the one gesture on a mixing desk that
makes things *louder*: every note would go on sounding on the far synth until
somebody found it.

It can never be complete, since a device can be unplugged mid-note. So the
transport bar has a **panic** button: all notes off, all sound off, pedal
released, on every open MIDI destination. It is an ordinary control, so you can
put it on a surface or under a physical button, which is where a panic wants to
be.

## Control surfaces

You make a **controller** in the **Controllers** window. It is named rather than
discovered: make it, call it something, and it exists before its hardware is
plugged in.

A controller **owns its ports**. Making one gives it a MIDI input for its
controls to arrive on, and switching **feedback** on gives it an output for
livemix to answer through. You neither make nor name those ports, and they are
ports rather than channels, so nothing can reroute what your mappings depend on.

Join it to the hardware in the routing matrix, where it appears under its own
name on the Inputs page, and on Outputs once it has feedback. Patch it as you
patch anything else. See [Port matching](port-matching).

**Protocol** says how its controls are read and how feedback is written back:
ordinary MIDI, or **MCU** for a surface that speaks Mackie Control.

Deleting a controller takes its ports with it. Mappings learned against it are
left naming something that is not there, and the mappings window offers them a
new controller rather than dropping them.

### Learning

Right-click any control, choose **MIDI learn**, then move the knob you want on
it. The control pulses while it waits and gives up after half a minute, because
a desk left armed binds the next stray message to whatever you last
right-clicked.

Nearly everything can be learned: a fader, a mute, a trim, a tap point, a plugin
parameter, the panic.

Only a *gesture* is learned. A clock tick arrives twenty-four times a beat and
active sensing every three hundred milliseconds, so a mapping on one of those
would be a control that moved in time with the music. livemix answers only to a
controller message or a note.

### Mappings

**MIDI mappings** in the windows menu lists every mapping: the control it
drives, the controller it listens to, the message it answers, and the press that
clears it. It is the only place a mapping can be *understood*, since learning
never tells you which controller number it picked. That is fine until two knobs
send the same one.

Two things there are worth correcting, because one message cannot tell them
apart.

**How the message is read.** A knob with a stop sends a position. An endless
encoder sends "one step that way", in one of three dialects. Learning assumes a
position, so an encoder left that way runs to one end and stays there.

**What happens when the two disagree.** The fader on screen and the fader on the
desk are rarely in the same place. *Wait to catch up* leaves the control dead
until the hardware passes where the mix is, which never moves anything
unexpectedly and feels broken until you know why. *Close the gap* moves by a
share of what is left, so the two converge without either jumping.

### Sharing a surface

**Share**, on the controller, lets livemix on another machine listen to it. That
machine takes it up itself, and it arrives there with its name attached, so it
can be mapped over there exactly as here.

That is what separates sharing from wiring a MIDI channel to a peer. A wire
carries the *events* and nothing about where they came from, and you cannot map
anything against a wire. Sharing carries the *controller*, which is the only
thing a mapping can name. It is also one-to-many: two mixers can listen to one
surface, which is the point on a desk with a monitor engineer.

An instrument crossing a link is wired in the matrix instead, because its notes
are a signal and a signal already has somewhere to arrive. See [Peers](peers).

Nothing is carried for a controller nobody took up.

### Taking one up

Look under **Shared by other machines**. **Listen** takes the controller up,
after which it behaves like any other, except that you give it no ports: what
feeds it arrives over the link.

**Drive** is separate, and only one machine may have it. It tells a motorised
fader where the mix is, and two mixers with different mixes would make one
surface's faders fight. Whoever asked first holds it, everybody sees which, and
it is released when that machine stops asking or its link goes.

A controller you took up stays in your list when its machine goes, drawn as
unavailable, the same as a local one whose cable is out.

### Motorised faders

A surface with motorised faders has to be told where things are, or it is wrong
the moment the mix moves without it. **Feedback** gives livemix an output to
tell it through.

Leave feedback off for a surface with nothing to move, and for one that echoes
back what it is sent, since that one will fight the mix it is driving. Only the
hardware knows which it is, which is why livemix asks rather than guessing.
