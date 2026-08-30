id: midi
title: MIDI
kind: reference
version: 0.0.0

livemix carries MIDI two ways, and they have nothing to do with each other.
Neither of them has to be on this machine — see [Peers](peers).

A **MIDI channel** is a channel of the desk that carries notes instead of audio:
patched, routed and metered like any other, and visibly not audio. A **control
surface** is hardware that drives the mixer — a knob that moves a fader, a pad
that presses a mute — and it is not on the desk at all.

## MIDI channels

Add one the way you add any channel; the button offers audio or MIDI. What you
get is a strip with no fader, no trim, no polarity and no effects, because none
of those mean anything to a message: a note is not a level, and there is nothing
to turn down.

It keeps its **mute**, which closes the path, and its **meter**, which is yellow
and says only that something went past — how recently, not how loud. A velocity
is how hard a key was struck and a controller has no loudness at all, so a
green-to-red ladder would be three degrees of something that has one.

Routing works exactly as it does for audio, except that livemix will not draw a
cell between a MIDI channel and an audio one: two sources feeding one
destination are *interleaved* by the moment they arrived rather than summed.

### Notes that were started

A note-on is a latch, and what clears it is a note-off somebody has to send. So
livemix keeps a note of what each route has started and finishes it whenever the
path closes — a mute, a route unticked, a channel deleted. Without that, muting
a channel mid-chord is the one gesture on a mixing desk that can make things
*louder*: every note goes on sounding on the far synth until a person finds it.

That can never be complete — a device unplugged mid-note, a message dropped —
so there is a **panic** on the transport bar: all notes off, all sound off and
the pedal released on every open MIDI destination, whatever livemix believes is
playing. It is a control like any other, which means it can go on a surface or
under a physical button, and under a physical button is where a panic actually
wants to be.

## Control surfaces

A **controller** is made in the **Controllers** window, and it is named rather
than found: make it, call it something, and it exists before its hardware has
been plugged in.

A controller **owns its ports**. Making one gives it a MIDI input that its
controls arrive on, and switching **feedback** on gives it an output that livemix
answers through. Nobody makes those ports and nobody names them, and they are
ports rather than channels, so nothing can reroute the thing your mappings depend
on.

What joins it to the hardware is the routing matrix, where the controller stands
under its own name on the Inputs page, and on the Outputs page once it has
feedback. It is patched to the device exactly as anything else is, which is
[Port matching](port-matching) doing its ordinary job.

**Protocol** says how a controller's controls are read and how feedback is
written back to it: ordinary MIDI, or **MCU** for a surface that speaks Mackie
Control.

Unmaking a controller takes its ports with it. Mappings learned against it are
left naming a controller that is not there, and the mappings window offers them
a new one rather than dropping them.

### Learning

Right-click any control and choose **MIDI learn**, then move the knob you want
it on. The control pulses while it waits; it stops on its own after half a
minute, because a desk left armed binds the next stray message to whatever was
last right-clicked.

Every control that can go on a control surface can be learned, which is nearly
all of them: a fader, a mute, a trim, a tap point, a plugin's parameter, the
panic.

Only a *gesture* is learned. A clock tick arrives twenty-four times a beat and
active sensing every three hundred milliseconds, so a mapping made on one of
those would be a control that moves in time with the music, and livemix answers
to a controller or a note and nothing else.

### Mappings

**MIDI mappings** in the windows menu lists every one: the control it drives,
the controller it listens to, the message it answers, and the press that clears it.
It is the only place a mapping can be *understood* — learning never says which
controller number it picked, which is fine until two knobs send the same one.

Two things there are worth correcting, because one message cannot tell them:

**How the message is read.** A knob with a stop sends a position; an endless
encoder sends "one step that way" and does it in one of three dialects. Learning
assumes a position, and an encoder set as one runs to an end and stays there.

**What happens when the two disagree.** The fader on screen and the fader on the
desk are rarely in the same place. *Wait to catch up* leaves the control dead
until the hardware passes where the mix already is, which never moves anything
unexpectedly and feels broken until you know why. *Close the gap* moves by a
share of what is left, so the two converge without either jumping.

### Sharing a surface with another machine

**Share**, on the controller, lets livemix on another machine listen to it. That
machine takes it up itself - nothing here names it - and it arrives over there
with its name still on it, so it can be mapped exactly as it is here.

That is what makes sharing different from wiring a MIDI channel to a peer. A
wire carries the *events* and nothing about where they came from, and nothing
can be mapped against a wire. Sharing carries the *controller*, which is the
only form a mapping can name. It is also one-to-many: two mixers can listen to one
surface, which is the point on a desk with a monitor engineer on it.

Sharing is for surfaces. An instrument crossing a link is wired in the matrix
instead — see [Peers](peers) — because its notes are a signal and a signal has
somewhere to arrive already.

Nothing is carried for a controller nobody has taken up, so a machine sharing a
surface nobody wants spends nothing on it.

### Taking one up

Under **Shared by other machines**, in the same window. **Listen** takes the
controller up; it then behaves like anything else in the list above, except that
it can be given no ports of its own - what feeds it arrives over the link.

**Drive** is a second thing to ask for, and only one machine may have it: it is
what tells a motorised fader where the mix is, and two mixers with different
mixes feeding one surface make its faders fight. The machine that asked first
holds it, everybody sees who, and it is let go when that machine stops asking or
its link goes away.

A controller you have taken up stays in your list when the machine it is on goes,
drawn as unavailable - the same as a local one whose cable is out, and for the
same reason.

### Motorised faders

A surface with motorised faders has to be told where things are, or it is wrong
the moment the mix moves without it. **Feedback**, on the controller, is what
gives livemix an output to tell it through.

Leave it off for a surface with nothing to move, and for one that echoes what it
is sent: that one will fight the mix it is driving. Only the hardware knows which
it is, which is why livemix asks rather than guessing.
