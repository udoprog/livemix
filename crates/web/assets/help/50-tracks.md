id: tracks
title: Tracks
kind: reference
version: 0.0.0

Tracks is livemix's tape. It records what a channel is already carrying, plays
it back into the desk, and keeps the audio on disk rather than in the database.

## The two things you work with

A **track** is one lane of the tape. It listens to one channel to record from,
and plays back into a channel, which does not have to be the same one. An
unnamed track is simply called after whatever it records.

A **take** is one block of audio sitting at a place on a lane. It has a start
and a length, so trimming it changes what is heard without touching the
recording underneath - moving the edges only narrows the window onto the
audio, it never cuts the audio itself.

## Making a lane

Arming a channel on the mixer grows a lane for it, which is the ordinary way
in: a track is about a channel, and arming says which one. The Tracks window
can also add a lane directly, for one you want before anything is feeding it
yet.

What a track records is its **tap**, the channel it listens to. A track with
no tap has nothing to record, and one whose channel has gone away says so
rather than quietly recording silence. See [The mixer](mixer).

## Playing back

A track plays into a channel, by default the one it recorded from. Changing
that plays a take recorded on one strip into a different one entirely.

Two mismatches are worth knowing about, since livemix draws the take either
way and says so, rather than quietly trying to fix it:

- **Channel count.** A two-channel take played into a mono channel, or the
  other way round, is placed rather than converted.
- **Sample rate.** A take recorded at a rate the graph is no longer running at
  is drawn but not played. livemix does not resample.

## Editing takes

The **playhead** is where the desk is currently reading from. Play, stop and
rewind all move it, and so does the cut tool, which leaves it exactly where it
cut.

The pointer itself is one of two tools, and whichever is in force is lit:

- The **hand** selects takes and moves them.
- The **cut** tool cuts whatever is under the pointer and leaves the playhead
  there.

Takes may overlap, and where they do, the one in front is the one heard.
**Forward** and **back** move a selected take through that stack, and a take
can also be **muted** on its own, so the lane plays whatever is underneath it
instead.

**Snap** decides whether a drag lands on anything at all, and the **grid**
decides how far apart the lines it can land on are. Given a tempo, the ruler
reads in bars instead of time.

## Crossfades

A take is not always one unbroken piece of audio. Cutting and rejoining takes
can build one out of several **parts**, each part being a stretch of one
**recording** - the actual audio file on disk, with a summary beside it that
its waveform is drawn from. A take that has only been recorded and trimmed has
a single part, which is why a take and a recording usually look like the same
thing; it is only once takes are joined that the difference starts to matter,
since the parts of one take can come from different recordings entirely.

Two parts of a take that overlap in time *are* a crossfade, and the overlap
is its length. Nothing stores that length separately, and there is no fade
length to type in anywhere, which catches people arriving from other desks.
Pulling the parts apart until they no longer touch leaves a gap, rather than a
crossfade of no length.

There are two ways to make one, and the difference between them is worth
knowing. Dragging one take onto another and letting go in the middle third of
the lane's height joins them, and the drag itself is what creates the overlap.
The top and bottom thirds stack instead, which is what a drop has always done.

**Crossfade**, in the take menu, joins two selected takes that *already*
overlap. It does not move them together, and two takes with a gap between them
are refused, since a crossfade across a gap would have to invent the audio it
fades over. The refusal moves nothing, so trying costs nothing.

**Separate** takes a crossfade apart again, leaving a take where each part
played.

### Reading one, and changing it

A crossing is drawn as two lines over the stretch the takes share, one falling
and one rising. Both come from the same function the mixer multiplies frames
by, so the picture is what will be heard rather than a drawing of it.

Dragging the crossing slides the later take against the earlier, which is how
a crossfade is made longer or shorter.

Right-clicking the lines opens the shape menu. Right-clicking a take anywhere
else opens that take's own menu. The two are deliberately different questions.

Stacking and crossfading are different things. Takes that merely overlap still
stack, and the top of the stack is still the one heard. A crossfade is one
take *joined* to another, playing both across the overlap.

Cutting through a crossfade divides both of its parts, since across the overlap
the take is playing two recordings at once. Neither side keeps a fade at the
cut itself: what is on the other side is the same audio, so there is nothing to
fade into.

### The shape of a crossing

One shape is stored per crossing and the far side is its mirror, so what is
being chosen is how the two sides meet.

- **Equal power** is the default, and is what most desks mean by a crossfade.
  Two unrelated recordings at half level each are quieter in the middle of the
  fade than at either end, which is heard as a dip. Equal power crosses at
  about -3 dB instead, holding the sum steady.
- **Linear** is right where both sides are the same audio, such as a take
  crossed against itself, since those add rather than sum in power.
- **Exponential** leaves silence slowly and arrives quickly, which keeps a
  quiet tail out of the way of what follows it.
- **S-curve** is slow at both ends and quick through the middle, the gentlest
  of the four on a seam that has to be inaudible.

A fade at the very start or end of a take has no neighbour to overlap, so those
two carry a length of their own.

## Where the audio is

Takes are written into the tracks directory, which is a setting rather than
one viewer's choice: every session looks at the same tape. Settings says where
it is.

Pointed at a folder that already holds audio, livemix touches none of it. Only
files it wrote itself are considered, by the name it writes them under.

## Takes that are set aside

**livemix never deletes a take's audio.** Audio that no take uses any more,
and that undo can no longer bring back, is moved aside rather than removed:
into a directory of its own, with a note saying what set it aside and when.

**Removed takes**, in Settings, is that list. Nothing there is deleted until
somebody says so, and an entry can be carried back by hand.

Takes that were undone or overwritten during a session turn up there, which is
the ordinary case. A whole directory set aside at once is not: it means
livemix started up unable to find the takes it expected, usually because the
tracks directory is pointing somewhere new or the wrong database was opened.
Check that before deleting anything.

## Exporting

Two exports sit side by side. One renders the selected tracks whole, as they
would be heard. The other writes out the selected takes on their own, and
appears only while something is selected.

