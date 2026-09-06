# Draft: control mixer leaves empty input sequences unacknowledged

Status: not submitted. Source checked on 2026-09-06; the reproduction below
has not been executed during this review. Add the affected runtime version and
reproduction log before submitting.

## Summary

An input buffer containing a valid sequence with no controls can remain marked
HAVE_DATA after the control mixer processes it. The producer then has no
per-input acknowledgement that the buffer can be reused.

## Source analysis

Checked the official PipeWire mirror's current `master` file against its latest
file-changing revision, `9eeb2f193029e014f6b0eb97813003a184d9a0c0`; the fetched
files were identical.

In `impl_node_process`, input collection validates the sequence, then tries to
read its first control. When no control is available, it continues to the next
input. The assignment of NEED_DATA occurs only after that check. Thus an empty
sequence skips the input acknowledgement. Invalid sequences take another early
exit with the same status consequence; their error policy may need separate
consideration. See [input collection, lines 745–780](https://github.com/PipeWire/pipewire/blob/9eeb2f193029e014f6b0eb97813003a184d9a0c0/spa/plugins/control/mixer.c#L745-L780).

The aggregate process return includes NEED_DATA, but the affected input's IO
status has not changed. This distinction is the suspected source of the
producer's buffer-reuse problem.

## Reported application impact

Livemix's earlier investigation recorded MIDI output buffers remaining occupied
after quiet cycles, eventually producing output xruns. Quiet cycles are common
for MIDI. This is historical application evidence, not a new reproduction
against the revision above.

Livemix now returns a quiet MIDI output buffer without publishing an empty
sequence. It also advertises a larger default output buffer pool. The relevant
local regression is `a_quiet_midi_output_gives_its_buffer_back` in
`crates/livemix/src/mixer/tests.rs`; it covers the application workaround, not
the upstream control mixer.

## Proposed regression procedure

1. Instantiate the control mixer with one application/control input and one
   output, valid formats, buffers, and IO areas.
2. Supply a valid empty sequence in the input buffer and set its IO to HAVE_DATA.
3. Make an output buffer available and process once.
4. Assert that the input is acknowledged as consumed and can be reused.
5. Repeat empty cycles, then send a nonempty sequence. Assert that the control
   is delivered and the producer continues making progress.
6. Cover synchronous and asynchronous IO, and an empty input beside a nonempty
   one. Decide and test the intended handling of malformed sequences separately.

Expected: valid empty sequences do not hold the producer's buffer indefinitely.
Source-derived expectation for the current code: step 4 leaves the input at
HAVE_DATA. This expectation still needs an executable upstream regression.

## Suggested direction

Handle input acknowledgement independently of whether the sequence contributes
an event to the merge. An empty input has no events to sort, but its buffer was
still supplied for this cycle. This is a suggested fix direction, not a tested
patch.
