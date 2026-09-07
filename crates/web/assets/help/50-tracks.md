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

The pointer itself is one of three tools, and whichever is in force is lit:

- The **hand** selects takes and moves them.
- The **cut** tool cuts whatever is under the pointer and leaves the playhead
  there.
- The **paint** tool drags out an empty take to play notes into. Take it up
  and drag across a lane: what comes out is a MIDI take of the length you
  dragged, with nothing in it yet, and the piano roll is where it is filled in.
  A press that does not move paints one step of the grid, and either edge can
  be pulled afterwards like any other take's.

Painting reaches for what is under the pointer no more than cutting does: a
drag that starts over a take, a note or a stem paints across them rather than
picking anything up. Only the hand moves things.

Takes may overlap, and where they do, the one in front is the one heard.
**Forward** and **back** move a selected take through that stack, and a take
can also be **muted** on its own, so the lane plays whatever is underneath it
instead.

**Snap** decides whether a drag lands on anything at all, and the **grid**
decides how far apart the lines it can land on are. Given a tempo, the ruler
reads in bars instead of time.

## Notes and the piano roll

A lane whose channel carries MIDI has no waveform to draw, so its takes are
drawn as a **piano roll** instead, and so does a take the paint tool drew out.
How a MIDI channel is made, and what it can be wired to, is on [MIDI](midi).

The roll on a lane is always live: there is no mode to enter and nothing to
open. A take drawn out with the paint tool is empty, and double-clicking
anywhere in it puts the first note there. **Edit notes** opens the same roll
in a pane under the list, with room to work in and a bar of its own: on the
lane's menu it opens every take on that track, and on a take's own menu it
opens that take alone.

### What the roll shows

The roll is one row per semitone: the black keys drawn darker, and every
octave marked. A note is a box standing on its own row, running from where it
starts to where it ends, and its colour says how hard it was struck. Resting
on a note says the same in words - `C4 96` - rather than in a sentence, so it
reads the same in every language.

Under the roll, where the take is drawn tall enough for one, is the **velocity
lane**: a strip carrying a stem for each note, standing as tall as the note was
struck hard. It is the one part of the roll you can work with the pointer
alone, and a short take leaves it out rather than squeezing the roll, since the
note's own colour says the same thing.

A lane does not show the whole keyboard. It shows the range its notes need,
with a semitone of room either side, so a take reads correctly the moment it
is drawn; a lane with nothing on it yet shows two octaves either side of
middle C, which is where a keyboard is played. The keyboard buttons on the
editor's bar show more or fewer notes and move the range up and down; holding
Alt and scrolling does the zoom over the roll itself, keeping whatever note is
under the pointer where it is, and Alt and Shift and scrolling moves the range
instead. **Fit the notes**, on the lane's own menu and on the bar, gives the
fitted range back.

Time on a MIDI lane is the timeline's own business: the same grid, the same
snap and the same zoom as the audio lanes beside it. A note edit is an
ordinary desk edit too, so the keyboard shortcuts over the window - undo,
select all, Escape to clear the selection - work over notes as they work over
takes.

### The gestures over the roll

- **Move.** Press a note and drag it: it moves in time and in pitch, and
  lands on the grid when snapping is on. Pressing while holding Ctrl, Shift
  or Cmd adds the note to what is already picked, and a drag then moves
  everything picked as one.
- **Trim.** A note has a head and a tail, and dragging either changes its
  length: the head drag moves where it starts, the tail drag moves where it
  ends, both snapping the way a move does.
- **Draw.** Double-click where there is no note and one is drawn there, one
  step of the grid long and struck as hard as the take's last note was, so
  drawing into a part matches what is already there. A take with nothing in
  it lends the middle of the range.
- **Velocity.** Drag a note's stem in the velocity lane below the roll: the
  floor of the strip is a note barely touched and the ceiling is one struck as
  hard as it goes, so the whole range is inside the strip however short it is
  drawn. Dragging a stem moves everything picked by the same amount, which
  keeps the shape of what was played. Holding Alt and dragging the note itself
  does the same thing far more finely, and **Louder** and **softer**, on the
  lane's menu, move the picked notes a step at a time. Double-clicking a stem
  puts that note back to the velocity a drawn note is struck at, which is a way
  home from a drag that went somewhere unhelpful.
- **Delete.** Delete or Backspace takes the picked notes out of the take.
- **Pick many.** Holding Alt and dragging across the empty roll picks every
  note the sweep covers; **Select all** on the lane's menu picks every note
  in the take.

Over a lane those all want Alt or a double-click, because a plain drag there
is the take's own. The editor below the list is where they are plain, and its
bar is where they are named.

### The editor and its bar

**Edit notes** opens the roll in a pane under the list. The pane keeps the
timeline's own time axis, so a note stays in register with the audio beside
it, and it adds the room to work.

The bar across the top of the pane answers for the notes, the way the bar
above the list answers for the takes. It carries:

- **What a press does.** **Notes** is the hand: press a note to move it,
  drag either end to trim it, and drag across empty roll to pick everything
  the sweep covers, with no key held. **Draw** is the brush: press to put a
  note down, and drag on to lay a run of them, one to each step of the grid -
  a hi-hat's worth in one gesture. Overshooting is taken back by deleting the
  extra notes rather than by dragging back over them. Without a grid there is
  no step to lay a run on, so the press draws its one note and the drag adds
  nothing; set a grid from the transport bar first.
- **Quantize**, which moves the picked notes onto the grid, or every note on
  the track where nothing is picked.
- **The keyboard**, shown more or fewer notes at a time and moved up and down
  the range, with the fit that gives the range back.
- **Close**, which shuts the pane. The split between the list and the pane is
  dragged on the line between them and is remembered.

Double-clicking empty roll in the pane draws a note under **Notes**, the way
it does on a lane.

Down the inner edge of the pane's head is a **keyboard**. Holding one of its
keys writes a note at the playhead, lasting as long as you hold the key, so a
line can be played in by hand rather than drawn. The playhead has to be inside
a take the pane is showing: outside every take there is nothing for the note
to belong to, and nothing is written.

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

