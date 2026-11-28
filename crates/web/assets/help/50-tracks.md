id: tracks
title: Tracks
kind: reference
version: 0.0.0

Tracks record audio or MIDI from the mixer and play it back into selected
channels. A **track** is a timeline lane; a **take** is a clip on that lane.
Several takes can use the same recording.

## Record a track

1. Arm an input, bus or output on the mixer to create a track for it.
2. Open **Tracks** and check the track's recording source and tap.
3. Choose **Audio**, **MIDI** or **Both**, where available.
4. Enable Record and start playback.

You can also add a track with **+** and set its source manually.
A track without a source records nothing. An unnamed track uses its source's
name. See [The mixer](mixer) for tap points.

Right-click a track's head along the left to open its menu. The menu holds the
track's **Colour**, which the head is then drawn in. Clear it and the head
reads like every other again.

Track mute and solo affect recorded playback. They do not mute live input or
change the mixer's solo selection.

### Put a recording on a track

1. Arm a strip, for example **Guitar**, from its menu to give it a track.
2. Open **Library** from the windows menu and choose **Import** in its
   **File** menu to add a WAV or FLAC file.
3. Drag the recording's name from the Library onto the track. It becomes a
   take where you drop it.

![A Guitar track holding an imported take](tracks-take.webp)

The buttons above the tracks pick a tool: the hand moves takes, the scissors
cut them and the brush paints MIDI takes. Right-click the time span at the
right, here **15.0s**, to zoom to a preset or to fit all takes.

## Play back

By default, a track plays back at its recording source and tap. Use
**Playback destination** in its menu to select a different channel or tap.

The transport controls play, stop and rewind. Click the time display to enter
a position, or click the ruler to move the playhead. **Return on stop** returns
to the position where playback began.

A take whose format differs from its destination is marked:

- **Channel count:** choose **Sum down** for a narrower destination or
  **Spread across** for a wider one. **Don't play** keeps it silent.
- **Sample rate:** the take stays silent. livemix does not resample recordings.

## Library and Player

The **Library** groups recordings in folders. Click a folder to expand it;
the Import button names the folder new recordings will enter. It takes WAV and
FLAC audio and livemix MIDI takes (.lmid), and MIDI recordings are listed with a note in
place of the play button. Use **New folder**
to add a folder, and its menu to rename or remove it. Folders and names belong
to the Library: filing or renaming a recording never moves or renames its
file. Only an empty folder can be removed, and the desk asks before it does;
move out what a folder holds first. Recordings come into the Library through
Import; audio files you put in the recordings folder yourself are not added.

**Activity**, beside **File**, lists what the Library is working on: imports,
waveform rebuilds and checks. Its button
turns while something runs and turns red when something fails; open it to
read why, and press **Clear finished** to put finished lines away.

Click a recording's name to show its details, change its name or folder, check
its file, rebuild its waveform, or view its history. Rebuild progress stays
visible across views and page reloads; playback can continue while it runs.
File history shows work in progress and updates each entry when it finishes.
Drag a recording's name onto a
track to place a take. Importing alone does not add anything to the timeline.

**Player** previews recordings independently of the transport. Use Play/Pause
and Restart, click its waveform to seek, or use the arrow keys to skip five
seconds. Choose **Output** to change where you hear it. **Play through** advances
through the playlist; closing Player stops and unloads its audio.

## Edit takes

| Tool or action | Result |
| --- | --- |
| Drag | Select and move takes in time or between tracks. |
| Cut | Split the take at the pointer and move the playhead there. |
| Paint | Drag to create an empty MIDI take, even over existing takes. |
| Drag an edge | Trim the take without changing the source recording. |
| Forward / Back | Change which overlapping take plays. |
| Mute take | Silence that take and play the take beneath it. |

A painted take keeps the drawn extent, including lengths shorter than one grid
step. A click without a drag creates a one-frame take. Resize it by dragging
its edges.

A MIDI take can be longer than the notes it holds: dragging either edge out
leaves empty space, which is where more notes go. An audio take cannot, because
there are no samples out there to play, so its edges stop at the recording.

Overlapping takes normally play only the topmost unmuted take. Use a crossfade
to blend them instead.

Undo and redo cover take and note edits. The full gesture list is in
**Settings > Keys and gestures**.

## Grid and zoom

Enable **Snap** to align edits with take edges, the playhead and grid lines.
Choose clock time or beats for the grid, then set its spacing. A beat grid
also uses tempo and time signature.

Scroll over a lane to zoom in time. The zoom menu offers preset spans and
**Fit all takes**. **Zoom around** selects the fixed point while zooming.

## Edit MIDI notes

MIDI takes display notes in a piano roll. Use **Edit notes** on a track to open
all its MIDI takes in the lower editor, or on a take to edit that take alone.
Double-click a MIDI take with the Drag tool to open that take in the editor.
See [MIDI](midi) for routing notes to instruments.

Drag the divider to resize the editor. It shares the tracks' time axis and
carries a ruler of its own above the notes. Click or drag that ruler to move
the playhead, the same as the ruler above the track list.

Scroll over the editor to zoom the pitch range. Zooming out reveals more
pitches. Modifiers do not change this gesture, and horizontal scrolling over
the editor does not move the timeline. Use the track list to adjust the time
view.

### Select, draw and resize

In the lower editor, select **Drag**:

- Click a note to select it; hold Ctrl, Shift or Cmd to add to the selection.
- Drag a note to change its time and pitch.
- Drag either edge to change its start or end.
- Drag empty space to select a group.
- A note drawn over the end of its take is cut to fit, and the transport bar
  says so until the next note that fits. Drag the take's end out first to
  make room.
- Press Delete or Backspace to remove selected notes.

Select **Paint** to add a note with a single click, or drag to set its length.
One gesture creates one note. Double-click empty editor space outside any take
to create a take with its first note.

The compact roll on a track supports the same edits, but plain dragging moves
the take. Hold Alt to edit its notes; double-click to open the take in the
lower editor.

### Velocity and pitch range

Note colour and the stems beneath the roll show velocity. Drag a stem to
adjust selected notes together, or hold Alt and drag a note for finer changes.
**Louder** and **Softer** adjust velocity in steps. Double-click a stem to reset
its note to the default drawing velocity.

Use the editor's pitch buttons to zoom or scroll vertically. Scrolling over
the editor zooms around the pitch under the pointer. In the compact lane roll,
Alt-scroll zooms pitch and Alt-Shift-scroll moves the pitch range. **Fit notes**
restores a view of the track's note range.

### Quantize and enter notes

**Quantize** aligns notes: the selected ones, or all the notes the editor shows
where nothing is selected. Choose a grid first.

The reading beside the press is the interval it will use, and pressing that
reading opens the same two modes the grid offers. Under a clock-time grid,
choose an interval in seconds. Under a beat grid, choose a note value - whole,
half, 1/4, 1/8, 1/16 and finer - and whether it is **Straight** or a
**Triplet**. A triplet is two thirds of the note it is named after, so three
1/8-note triplets fill one 1/4 note. **Follow the grid** puts the choice back on
the lines that are drawn.

**Starts** and **Lengths** beside it choose what it aligns - where each note
begins, how long it is held, or both. A note already on a line stays where it
was played, so pressing twice is pressing once, and a note held for less than
one step is held for one step rather than disappearing.

Hold a key on the editor's keyboard to write a note at the playhead for the
duration of the press. The playhead must be inside a visible take.

## Crossfades

To blend two takes, either:

- Drag one onto the other and drop in the middle third of the lane's height.
  Dropping in the top or bottom third stacks them instead.
- Select two overlapping takes and choose **Crossfade**.

The result is one take containing both parts. Their overlap determines the
crossfade length. Takes separated by a gap cannot be crossfaded.

Drag the crossing to move the later part and change the overlap.
Right-click the crossing to choose its shape:

| Shape | Use |
| --- | --- |
| Equal power | Default for unrelated recordings; reduces a perceived dip at the midpoint. |
| Linear | Matching or strongly correlated recordings. |
| Exponential | A gradual start and steeper finish. |
| S-curve | Gradual changes at both ends, faster through the middle. |

**Separate** turns the parts back into individual takes. Cutting within a
crossfade splits both parts at the cut.

The fade at the start or end of a take has its own adjustable length.

## Import and export

Use **Import** on a track to place a WAV, a FLAC or a livemix MIDI take at the playhead. Its sample rate and
format are preserved, and a FLAC stays a FLAC.

**Export tracks** renders selected tracks as they play. **Export takes** writes
selected takes individually.

## Recording files and recovery

Set the recordings folder in **Settings > Tracks**. Audio recordings are
32-bit float WAV files at the current sample rate. MIDI recordings store
events separately. All sessions share these recordings. Each file is named
after a code livemix gives the recording rather than after what the Library
calls it.

**Keep new takes as** chooses how audio takes are kept. **FLAC, compressed
after Stop** records each take as a WAV, as always, and then turns it into a
FLAC file of about half the size once it stops. The FLAC is checked against
the WAV before the WAV is removed, so a take is never left without its audio.
A FLAC holds 24-bit samples, far finer than anything you can hear; a take
louder than full scale stays a WAV, because a FLAC cannot hold it without
clipping, and its details in the Library say **Kept as WAV**. Takes recorded
before the change stay as they are; to convert one, choose **Convert to
FLAC** on its menu in the Library. Its WAV goes to **Trash**, and restoring
it from there brings it back as a recording of its own beside the FLAC one.

**FLAC, recorded compressed** writes each take as a FLAC while it records,
so no WAV is ever written and a take needs about half the space from the
start. Because a FLAC cannot go louder than full scale, anything louder is
cut off at full scale, and the take's details in the Library say
**Clipped**. If livemix stops unexpectedly while recording, at most the last
moment of the take is lost: the next time it starts, the take is cut back to
the last part that was written in full, and its history says what was
dropped.

Waveforms are kept apart from the recordings, in the waveforms folder set
below the recordings folder. They are made from the recordings, so a change
takes effect at once: the new folder fills again as waveforms are shown, and
the old folder is left as it was, to remove yourself when you no longer need
it.

Edits change which parts of a recording play, not the source file. Removing
a take, a track or a project never removes its recordings: livemix never sets
a recording aside by itself. A recording stays in the Library until you remove
it there.

A recording you remove from the Library goes to **Trash**, at the foot of
the Library, and its audio file stays where it was recorded. Restore an entry
there to bring it back. **Delete from disk**, there or on any recording's
menu, deletes the audio for good; **Empty** deletes everything in Trash.
Pick several with Ctrl-click to restore or delete them together.

livemix only manages files it created; unrelated files in the folder are
left alone.
