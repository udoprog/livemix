id: midi
title: MIDI
kind: reference
version: 0.0.0

livemix handles MIDI in two unrelated ways.

A **MIDI channel** is a channel of the desk carrying notes instead of audio,
patched, routed and metered like any other. A **control surface** is hardware
that drives the mixer, such as a knob that moves a fader. It is not on the desk
at all.

Neither has to be plugged into this machine. See [Peers](peers).

## MIDI channels

Add one the way any channel is added; the button offers audio or MIDI. The strip
has no fader, no trim, no polarity and no effects, since none of those mean
anything to a message. A note is not a level.

Here is one channel of each kind, running. The audio strip is on the left.

```livemix
midi
```

A MIDI strip keeps its **mute**, which closes the path, and its **meter**, which
is yellow. The yellow bar says that something went past and roughly how hard,
not how loud the channel is. Velocity is how hard a key was struck, and a
controller message has no loudness at all.

The same two meters appear wherever channels are named away from the mixer, such
as on the routing matrix:

```livemix
midi-channel
```

Routing works as it does for audio, with one exception: livemix will not draw a
cell between a MIDI channel and an audio one. Two MIDI sources feeding one
destination are *interleaved* by arrival time rather than summed.

### Notes that were started

A note goes on sounding until something sends a note-off. So when a path closes,
whether by a mute, a route unticked or a channel deleted, livemix finishes the
notes it started there. Without that, muting mid-chord would leave every note
sounding on the far synth.

That cannot catch everything, since a device can be unplugged mid-note. The
transport bar has a **panic** button for the rest: all notes off, all sound off
and pedal released, on every open MIDI destination. It is an ordinary control,
so it can be mapped to a surface or a physical button.

## Watching the traffic

The meter says that something went past. The **MIDI traffic** window says what.
It is the window to open when a channel is patched and its meter is moving but
nothing happens at the far end, or when a knob does nothing and it is not clear
whether livemix heard it at all.

**Watch MIDI**, on a channel's own menu, attaches the window to that channel and
opens it. The head of the window is a list, **Listening to**, of everything it
currently hears: every controller, which is always there, and any channel
somebody has attached. Each row says where it stands, whether that is listening
with something arrived, patched with nothing arrived yet, naming hardware that
is not plugged in, or fed from another machine over a link.

A channel is let go of from its row in that list. What it already heard stays in
the log, since that traffic is usually the thing being chased. **Clear** is what
throws messages away, and it empties the log on the desk and in every window
watching it.

A controller's traffic is read in that controller's own vocabulary, because a
controller says what its numbers mean. A channel has nothing to say what its
numbers mean, so its traffic is shown raw. Watching a channel some controller
already reads adds nothing, and no message is drawn twice.

## Control surfaces

A **controller** is made in the **Controllers** window. It is named rather than
discovered: make it, call it something, and it exists before its hardware is
plugged in.

A controller **owns its ports**. Making one gives it a MIDI input for its
controls to arrive on, and switching **feedback** on gives it an output for
livemix to answer through. Those ports are neither made nor named by hand, and
they are ports rather than channels, so nothing can reroute what a mapping
depends on.

The routing matrix joins it to the hardware, where the controller stands under
its own name on the Inputs page, and on Outputs once it has feedback. It is
patched like anything else. See [Port matching](port-matching).

**Protocol** says how its controls are read and how feedback is written back:
ordinary MIDI, or **MCU** for a surface that speaks Mackie Control.

Deleting a controller takes its ports with it. Mappings learned against it are
left naming something that is not there, and the mappings window offers them a
new controller rather than dropping them.

### Learning

Right-click any control, choose **MIDI learn**, then move the knob it should sit
on. The control pulses while it waits and gives up after half a minute, since a
desk left armed binds the next stray message to whatever was last right-clicked.

Nearly everything can be learned: a fader, a mute, a trim, a tap point, a plugin
parameter, the panic.

Only a *gesture* is learned. A clock tick arrives twenty-four times a beat and
active sensing every three hundred milliseconds, so a mapping on either would
move in time with the music. livemix answers only to a controller message or a
note.

### Mappings

**MIDI mappings** in the windows menu lists every mapping: the control it
drives, the controller it listens to, the message it answers, and the press that
clears it. Learning never says which controller number it picked, which only
matters once two knobs send the same one.

Two things there are worth correcting, since one message cannot tell them apart.

**How the message is read.** A knob with a stop sends a position. An endless
encoder sends "one step that way", in one of three dialects. Learning assumes a
position, so an encoder left that way runs to one end and stays there.

**What happens when the two disagree.** The fader on screen and the fader on the
desk are rarely in the same place. *Wait to catch up* leaves the control dead
until the hardware passes where the mix already is, which never moves anything
unexpectedly and feels broken until the reason is known. *Close the gap* moves
by a share of what is left, so the two converge without either jumping.

### Sharing a surface

**Share**, on the controller, lets livemix on another machine listen to it. That
machine takes it up itself, and it arrives there with its name attached, so it
can be mapped over there exactly as here.

Wiring a MIDI channel to a peer is not the same thing. A wire carries the
*events* and nothing about where they came from, and nothing can be mapped
against a wire. Sharing carries the *controller*, which is the only thing a
mapping can name. It is also one-to-many, so two mixers can listen to one
surface.

An instrument crossing a link is wired in the matrix instead, since its notes
are a signal and a signal already has somewhere to arrive. See [Peers](peers).

Nothing is carried for a controller nobody has taken up.

### Taking one up

Shared controllers are listed under **Shared by other machines**. **Listen**
takes one up, after which it behaves like any other, except that it is given no
ports: what feeds it arrives over the link.

**Drive** is separate, and only one machine may have it. It tells a motorised
fader where the mix is, and two mixers with different mixes would make one
surface's faders fight. Whichever machine asked first holds it, everybody sees
which, and it is released when that machine stops asking or its link goes.

A controller taken up stays in the list when the machine it lives on goes away,
drawn as unavailable, the same as a local one whose cable is out.

### Motorised faders

A surface with motorised faders has to be told where things are, or it is wrong
the moment the mix moves without it. **Feedback** gives livemix an output to
tell it through.

Leave feedback off for a surface with nothing to move, and for one that echoes
back what it is sent, since that one will fight the mix it is driving. Only the
hardware knows which it is, so livemix asks rather than guessing.
