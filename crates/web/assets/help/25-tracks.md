id: tracks
title: Tracks
kind: reference
version: 0.0.0

Tracks is livemix's tape. It records what the desk is already carrying, plays it
back into the desk, and keeps the audio on disk rather than in the database.

## What there is

A **track** is one lane. It taps a channel to record from and plays back into a
channel, which need not be the same one. A track you do not name is called after
whatever it records.

A **take** is one recording sitting at a place on a lane. It has a start, a
length, and a window onto the audio behind it, so trimming a take changes what
you hear without touching the recording.

A **recording** is the audio itself: one file per take, plus a summary beside it
that the waveform is drawn from.

The **playhead** is where the desk is reading. Play, stop and rewind move it, and
so does the cut tool, which leaves it where it cut.

## Making a lane

Arm a channel on the mixer and it grows a lane. That is the ordinary way in: a
track is about a channel, and arming says which. The Tracks window can also add
a lane directly, for one you want before deciding what feeds it.

What a track records is its **tap**, the channel it listens to. A track with no
tap has nothing to record, and one whose channel has gone away says so rather
than recording silence. See [The mixer](mixer).

## Playing back

A track plays into a channel, by default the one it recorded from. Change it to
play a take recorded on one strip into another.

Two mismatches are worth knowing, because livemix draws the take either way and
tells you rather than quietly fixing it:

- **Channel count.** A two-channel take played into a mono channel, or the other
  way round, is placed rather than converted.
- **Sample rate.** A take recorded at a rate the graph is no longer running at is
  drawn but not played. livemix does not resample.

## Editing takes

The pointer is one of two tools, and the one in force is lit:

- The **hand** selects takes and moves them.
- The **cut** cuts whatever is under the pointer and leaves the playhead there.

Takes may overlap, and where they do you hear the one in front. **Forward** and
**back** move a selected take through that stack. A take can also be **muted** on
its own, so the lane plays whatever is underneath it.

**Snap** decides whether a drag lands on anything; the **grid** decides how far
apart the lines it lands on are. Give the window a tempo and the ruler reads in
bars instead of time.

## Where the audio is

Takes are written into the tracks directory, which is a setting rather than one
viewer's choice: every session looks at the same tape. Settings says where it
is.

Point it at a folder that already holds audio and nothing of yours is touched.
livemix only considers files it wrote itself, by the name it writes them under.

## Takes that are set aside

**livemix never deletes a take's audio.** A recording is kept as long as
anything still names it, and what can name it is either a take on a lane or a
step of the edit history that could bring one back.

When a pass finds a recording that nothing names, it does not delete the file.
It moves the audio into a directory of its own and writes a note beside it
saying what set it aside and when. **Removed takes**, in Settings, is that list.
Nothing there is deleted until you say so, and you can carry an entry back by
hand.

Two passes collect. One runs **after recording**, and finds the audio of a take
undone or overwritten while the desk was running, which is the ordinary case.
The other runs **at startup**. A whole directory collected there at once means
the desk came up naming nothing: an empty or unexpected database, or the tracks
directory pointed somewhere new. That is a fault to look into rather than a
tidy-up, which is exactly why the audio is kept.

## Exporting

Two exports sit side by side. One renders the selected tracks whole, as they
would be heard. The other writes out the selected takes on their own, and only
appears while something is selected.
