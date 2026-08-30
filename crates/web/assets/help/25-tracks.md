id: tracks
title: Tracks
kind: reference
version: 0.0.0

Tracks is livemix's tape. It records what the desk is already carrying, plays it
back into the desk, and keeps the audio on disk rather than in the database.

## What there is

A **track** is one lane. It taps a channel to record from and plays back into a
channel, which need not be the same one. An unnamed track is called after
whatever it records.

A **take** is one recording sitting at a place on a lane. It has a start, a
length, and a window onto the audio behind it, so trimming a take changes what
is heard without touching the recording.

A **recording** is the audio itself: one file per take, plus a summary beside it
that the waveform is drawn from.

The **playhead** is where the desk is reading. Play, stop and rewind move it, and
so does the cut tool, which leaves it where it cut.

## Making a lane

Arming a channel on the mixer grows a lane, which is the ordinary way in: a
track is about a channel, and arming says which. The Tracks window can also add
a lane directly, for one wanted before anything feeds it.

What a track records is its **tap**, the channel it listens to. A track with no
tap has nothing to record, and one whose channel has gone away says so rather
than recording silence. See [The mixer](mixer).

## Playing back

A track plays into a channel, by default the one it recorded from. Changing it
plays a take recorded on one strip into another.

Two mismatches are worth knowing, since livemix draws the take either way and
says so rather than quietly fixing it:

- **Channel count.** A two-channel take played into a mono channel, or the other
  way round, is placed rather than converted.
- **Sample rate.** A take recorded at a rate the graph is no longer running at is
  drawn but not played. livemix does not resample.

## Editing takes

The pointer is one of two tools, and the one in force is lit:

- The **hand** selects takes and moves them.
- The **cut** cuts whatever is under the pointer and leaves the playhead there.

Takes may overlap, and where they do the one in front is the one heard.
**Forward** and **back** move a selected take through that stack. A take can also
be **muted** on its own, so the lane plays whatever is underneath it.

**Snap** decides whether a drag lands on anything, and the **grid** decides how
far apart the lines it lands on are. Given a tempo, the ruler reads in bars
instead of time.

## Where the audio is

Takes are written into the tracks directory, which is a setting rather than one
viewer's choice: every session looks at the same tape. Settings says where it
is.

Pointed at a folder that already holds audio, livemix touches none of it. Only
files it wrote itself are considered, by the name it writes them under.

## Takes that are set aside

**livemix never deletes a take's audio.** A recording is kept as long as
anything still names it, and what can name it is a take on a lane or a step of
the edit history that could bring one back.

A recording that nothing names any more is not unlinked. The audio is moved into
a directory of its own, with a note beside it saying what set it aside and when.
**Removed takes**, in Settings, is that list. Nothing there is deleted until
somebody says so, and an entry can be carried back by hand.

Two passes collect. The one **after recording** picks up takes that were undone
or overwritten while the desk was running, which is the ordinary case. The one
**at startup** should find almost nothing. A whole directory collected there at
once means the desk came up naming nothing: an empty or unexpected database, or
the tracks directory pointing somewhere new. That is worth looking into before
anything is deleted.

## Exporting

Two exports sit side by side. One renders the selected tracks whole, as they
would be heard. The other writes out the selected takes on their own, and
appears only while something is selected.
