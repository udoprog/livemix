id: tracks
title: Tracks
kind: reference
version: 0.0.0

Tracks is livemix's tape. It records what the desk is already carrying, plays it
back into the desk, and keeps what it recorded on disk rather than in the
database.

## What there is

A **track** is one lane. It taps a channel of the desk to record from, and it
plays back into a channel, which need not be the same one. Left unnamed, a track
is called after whatever it records.

A **take** is one recording sitting at a place on a lane. It has a start, a
length, and a window onto the audio behind it, so trimming a take moves what part
of the recording you hear without touching the recording.

A **recording** is the audio itself: one file per take, written while the tape
rolls, plus a summary alongside it that is what the waveform is drawn from. A
recording is kept for as long as something names it, and set aside rather than
deleted once nothing does.

The **playhead** is where the desk is reading. Play, stop and rewind move it;
so does the cut tool, which puts it where it cut.

## Making a lane

Arm a channel on the mixer and it grows a lane. That is the ordinary way in: a
track is about a channel, and arming says which. The Tracks window can also add
one directly, for a lane you want before you have decided what feeds it.

What a track records is its **tap**: the channel of the desk it listens to. A
track with no tap has nothing to record, and one whose channel has gone away says
so rather than recording silence. See [The mixer](mixer) for what the channels
are.

## Playing back

A track plays into a channel, and by default that is the channel it was recorded
from. Changing it is how a take recorded on one strip is played into another.

Two mismatches are worth knowing, because livemix draws the take either way and
says so rather than quietly fixing it:

- **Channel count.** A take recorded with two channels played into a mono
  channel, or the other way about, is placed rather than converted.
- **Sample rate.** A take recorded at a rate the graph is no longer running at
  is drawn but not played. livemix does not resample.

## Editing takes

The pointer is one of two tools, and the one in force is lit:

- The **hand** selects takes and moves them.
- The **cut** cuts whatever is under the pointer and leaves the playhead there.

Takes may overlap, and where they do the one in front is the one you hear.
**Forward** and **back** move a selected take through that stack, and a take can
be **muted** on its own, so the lane plays whatever is underneath it instead.

**Snap** decides whether a drag lands on anything; the **grid** decides how far
apart the lines it lands on are. Give the window a tempo and the ruler is read in
bars instead of in time.

## Where the audio is

Takes are written into the tracks directory, which is a setting rather than one
viewer's choice: every session is looking at the same tape. Settings says where
it is.

Point it at a folder that already holds audio and nothing of yours is touched:
livemix only considers files it wrote, by the name it writes them under.

## Takes that are set aside

**livemix never deletes a take's audio.** A recording is kept as long as anything
names it, and what can name it is a take on a lane or a step of the edit history
that could bring one back.

When a pass finds a recording that nothing names any more, it does not unlink the
file. It moves the audio into a directory of its own and writes a note beside it
saying what set it aside and when. **Removed takes**, in Settings, is that list:
what was set aside, why, and by which pass. Nothing there is deleted until you
say so, and an entry can be carried back by hand.

Two passes collect. One runs **after recording**, and what it finds is the audio
of a take that was undone or overwritten while the desk was running - the
ordinary case. The other runs **at startup**, and a whole directory collected at
once there means the desk came up naming nothing: an empty or unexpected
database, or the tracks directory pointed somewhere new. That is a fault to look
into rather than a tidy-up, which is exactly why the audio is kept.

## Exporting

Two exports, side by side. One renders the selected tracks whole, as they would
be heard. The other writes out the selected takes on their own. The second only
appears while something is picked.
