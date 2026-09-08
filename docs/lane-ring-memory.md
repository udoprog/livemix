# Lane ring provisioning

Measured on 2026-09-08, based on main `d3ed3c07`, using
`tracks::tests::measure_lane_ring_provisioning` in the livemix library.
This measures allocated ring backing storage, with capture and playback counted
together. It does not change the provisioning model.

## Method

The probe calls `Exchange::provision` for 1, 16, 64 and 128 simultaneous lanes
at 48 and 96 kHz. It claims both ends and counts each backing allocation once:
an empty audio producer's free sample count times `size_of::<f32>()`, plus
each event producer's capacity in bytes. All lanes remain allocated until the
count is complete. The probe then sends samples and MIDI through both directions
and checks the received data and the presence or absence of every ring.

It reuses lane identifiers across mono, stereo, MIDI, combined audio/MIDI and
capture-selection changes. Playback retains both formats while capture changes
to audio only, MIDI only and neither. These checks exercise the exchange, not
the UI or backend's selection policy. `audio::control::refresh_tracks` derives
capture from the selected capture kinds and playback independently from the feed.

Run explicitly; the measurement is ignored during ordinary tests because it
allocates up to 576 MiB of ring backing storage:

```sh
RUST_MIN_STACK=1073741824 cargo test -p livemix --lib tracks::tests::measure_lane_ring_provisioning -- --ignored --nocapture
```

## Results

MiB means 1,048,576 bytes. Each row below includes both capture and playback.
For mono, stereo, MIDI and stereo plus MIDI, both directions have the same format.

| Rate | Lane format | 1 lane | 16 lanes | 64 lanes | 128 lanes |
| --- | --- | ---: | ---: | ---: | ---: |
| 48 kHz | Mono | 1 | 16 | 64 | 128 |
| 48 kHz | Stereo | 2 | 32 | 128 | 256 |
| 48 kHz | MIDI | 0.5 | 8 | 32 | 64 |
| 48 kHz | Stereo + MIDI | 2.5 | 40 | 160 | 320 |
| 48 kHz | Audio capture / stereo + MIDI playback | 2.25 | 36 | 144 | 288 |
| 48 kHz | MIDI capture / stereo + MIDI playback | 1.5 | 24 | 96 | 192 |
| 48 kHz | No capture / stereo + MIDI playback | 1.25 | 20 | 80 | 160 |
| 96 kHz | Mono | 2 | 32 | 128 | 256 |
| 96 kHz | Stereo | 4 | 64 | 256 | 512 |
| 96 kHz | MIDI | 0.5 | 8 | 32 | 64 |
| 96 kHz | Stereo + MIDI | 4.5 | 72 | 288 | 576 |
| 96 kHz | Audio capture / stereo + MIDI playback | 4.25 | 68 | 272 | 544 |
| 96 kHz | MIDI capture / stereo + MIDI playback | 2.5 | 40 | 160 | 320 |
| 96 kHz | No capture / stereo + MIDI playback | 2.25 | 36 | 144 | 288 |

An audio ring holds the next power of two above two seconds of interleaved
samples, subject to the block-size floor. At 48 kHz stereo this is 262,144
samples, or 1 MiB per direction. At 96 kHz it is 2 MiB per direction.
Each MIDI ring holds 262,144 bytes (256 KiB), independent of sample rate.
Thus 256 KiB describes one MIDI ring; it is not a combined lane total.
Neither an older 256 KB nor 384 KB figure establishes total lane memory.

## Limits

These are ring payload capacities, not process RSS or total lane memory.
They exclude ring metadata and Arc headers, allocator overhead, exchange maps,
capture/playback scratch buffers, MIDI output and pending buffers, note tracking,
disk read-ahead and file buffers, and shared store scratch space. Those costs
must be measured separately before claiming an application-wide total.

The probe releases claimed ends before provisioning the next format. During a
real handoff, old claimed rings can coexist with replacements until their owners
release them; the table is not a bound on that transient peak. The existing
`reprovision_cannot_split_a_disk_claims_formats_from_its_ring_ends` test checks
old and replacement generations together, including a rate and width change.

No capacity reduction, lazy allocation or other redesign is proposed here.
Any later change must preserve playback independently of capture selection and
provide every required ring after format changes.
