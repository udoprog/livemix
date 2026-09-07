id: midi
title: MIDI
kind: reference
version: 0.0.0

livemix handles MIDI in two separate ways, and it helps to keep them apart from
the start:

- A channel with **MIDI support** carries notes and controller messages,
  alongside audio when audio channels are configured. It is patched, routed
  and metered like any other channel.
- A **controller** is a piece of hardware, such as a knob box or a fader
  bank, that drives livemix's own controls - a fader, a mute - rather than
  carrying anything through the mix. It does not sit on the desk at all.

Neither one has to be plugged into this machine directly - see [Peers](peers).

## MIDI channels

Open a channel's settings and turn on **MIDI support**. Routing then shows a
MIDI endpoint beside its audio endpoints. **Audio channels** can be None,
Mono or Stereo independently; None makes a channel that carries only MIDI.
The add button's MIDI choice is a shortcut to that setup. A bus is set up the
same way and from the same two settings.

A channel that carries notes keeps every control it has, whether or not
anything is playing into it yet, and its MIDI meter is drawn because the switch
is on rather than because something arrived. What is not drawn is an audio bar
on a channel with no audio channels, because a bar for something that is not
there would say the wrong thing. A channel with audio channels can host audio
effects. To turn incoming notes into audio, route the channel's MIDI into a bus
with a synthesizer in its effects chain; channel effects do not receive MIDI.

Enable the **Virtual Instrument** in Settings, then connect its MIDI output
to any channel with MIDI support in Routing. Clicking or typing notes in the
Virtual Instrument window feeds every channel connected to it.

Here is one channel of each kind, running side by side. The audio strip is on
the left.

```livemix
midi
```

A MIDI strip keeps its **mute**, which closes the path, and its **meter**,
which is yellow. That yellow bar says that something went past, and roughly
how hard - not how loud the channel is. Velocity is how hard a key was struck,
and a plain controller message has no loudness at all.

The same two meters appear anywhere channels are named away from the mixer,
such as on the routing matrix:

```livemix
midi-channel
```

Audio endpoints connect to audio endpoints, and MIDI endpoints to MIDI
endpoints. A bus can carry both. Where two MIDI sources feed one destination,
their messages are interleaved by arrival time rather than summed like audio.

### Notes that were left on

A note goes on sounding until something sends a note-off, so livemix finishes
the notes it started whenever a path closes - by a mute, an unticked route, or
a deleted channel. Without that, muting mid-chord would leave every note still
sounding on the far synth.

That cannot catch everything, since a device can be unplugged mid-note. For
the rest, the transport bar has a **panic** button: all notes off, all sound
off and pedal released, on every open MIDI destination at once. It is an
ordinary control, so it can be mapped to a surface or a physical button too.

## Watching the traffic

A meter only says that something went past; the **MIDI traffic** window says
what. Open it when a channel is patched and its meter is moving but nothing
happens at the far end, or when a knob does nothing and it is unclear whether
livemix heard it at all.

**Watch MIDI**, on a channel's own menu, attaches the window to that channel
and opens it. At the top is **Listening to**, a list of everything the window
currently hears: every controller, which is always listed, plus any channel
you have attached. Each row says where it stands - listening with messages
already arriving, patched but silent so far, naming hardware that is not
plugged in, or fed from another machine over a link.

A channel is let go of from its own row in that list; what it already heard
stays in the log, since that is usually the thing being chased. **Clear**
throws messages away instead, emptying the log everywhere it is being watched.

A controller's traffic is read in that controller's own vocabulary, since a
controller can say what its numbers mean. A plain channel cannot say what its
numbers mean, so its traffic is shown raw - and watching a channel some
controller already reads adds nothing, since no message is drawn twice.

## Controllers

A controller is made in the **Controllers** window, and it is named rather
than discovered: make it, call it something, and it already exists before its
hardware is even plugged in.

A controller **owns its ports**. Making one gives it a MIDI input for its
controls to arrive on, and switching **feedback** on gives it an output for
livemix to answer through in turn. Those ports are neither made nor named by
hand, and they are ports rather than channels, so nothing can reroute what a
mapping depends on.

The routing matrix is where a controller is joined to its hardware: it stands
under its own name on the Inputs page, and on Outputs too once it has
feedback. It is patched like anything else. See [Port matching](port-matching).

**Protocol** says how its controls are read and how feedback is written back:
ordinary MIDI, or **MCU** for a controller that speaks Mackie Control, where
every fader and button already has a fixed meaning built into the protocol
itself.

Deleting a controller takes its ports with it. Any mappings learned against it
are left naming something that is no longer there, and the mappings window
offers to give them a new controller rather than dropping them outright.

### Learning

Right-click any control, choose **MIDI learn**, then move the knob it should
sit on. The control pulses while it waits, and gives up after half a minute,
since a desk left armed would otherwise bind the next stray message to
whatever was last right-clicked.

Nearly everything can be learned this way: a fader, a mute, a trim, a tap
point, a plugin parameter, even the panic button.

Only a *gesture* is learned, never a clock. A MIDI clock tick arrives
twenty-four times a beat and active sensing every three hundred milliseconds,
and a mapping on either would move in time with the music rather than in
response to a press. livemix only answers to an actual controller message or
a note.

### Mappings

**MIDI mappings**, in the windows menu, lists every mapping there is: the
control it drives, the controller it listens to, the message it answers, and
a press that clears it. Learning never says which controller number it
picked, which only matters once two knobs happen to send the same one.

Two things there are worth knowing, since a single message cannot always tell
them apart on its own:

- **How the message is read.** A knob with a stop sends a fixed position. An
  endless encoder instead sends "one step that way", in one of three
  dialects. Learning assumes a fixed position by default, so an encoder left
  that way runs to one end and stays there - correct it in the mapping.
- **What happens when the two disagree.** The fader on screen and the fader
  on the hardware are rarely in the exact same place. *Wait to catch up*
  leaves the control dead until the hardware physically passes where the mix
  already is - nothing jumps, but it feels broken until you know why. *Close
  the gap* instead moves by a share of what is left each time, so the two
  converge without either one jumping.

### Sharing a controller

**Share**, on the controller, lets another livemix on the network listen to
it. That machine takes it up on its own end, and it arrives there with its
name attached, so it can be mapped over there exactly as it is here.

Wiring a MIDI channel to a peer is a different thing entirely. A wire carries
the *events* and nothing about where they came from, so nothing can be mapped
against a wire. Sharing carries the *controller* itself, which is the only
thing a mapping can name - and it is one-to-many, so two mixers can listen to
the same controller at once.

An instrument crossing a link is wired in the matrix instead, since its notes
are an ordinary signal with somewhere to arrive already. See [Peers](peers).

Nothing is carried at all for a controller nobody has taken up.

### Taking one up

Shared controllers are listed under **Shared by other machines**. **Listen**
takes one up, after which it behaves like any other controller, except that
it is given no ports of its own: what feeds it arrives entirely over the
link.

**Drive** is a separate switch, and only one machine may hold it at a time.
It tells a motorised fader where the mix currently sits, and two mixers with
different mixes would otherwise make one controller's faders fight each other.
Whichever machine asks for it first holds it; everybody can see which one,
and it is released the moment that machine stops asking or its link goes
down.

A controller taken up stays in the list even once the machine it lives on
goes away, drawn as unavailable - the same as a local one whose cable has
been pulled out.

### Motorised faders

A controller with motorised faders has to be told where things are, or it is
wrong the moment the mix moves without it. **Feedback** gives livemix an
output to tell it through.

Leave feedback off for a controller with nothing to move, and for one that
echoes back whatever it is sent, since that one would fight the mix it is
meant to be driving. Only the hardware itself knows which kind it is, so
livemix asks rather than guessing.
