# Cost of publishing lane arrangements after a note edit

Measured on 2026-09-08 against main `7700e493`. The current note-edit path
increments the global note revision and calls `SharedState::restate_lanes`.
That function holds the track-map mutex while hashing every lane's snippets and
storing each resulting arrangement number. It does not reconstruct lane objects.

## Method

The explicitly ignored `measure_restate_lanes` library test builds 1, 32, 128
and 512 lanes with 0, 8 or 64 completed, single-part snippets per lane. Each
lane names a different recording, so a note edit to one recording would affect
only one lane if invalidation were selective. There is no recording-file access
in this function, so the fixture needs no files or running mixer.

For each fixture, the probe changes the global note revision, times only
`restate_lanes`, then checks every lane's published hash against
`arrangement_of`. Setup, revision increment, validation and output are outside
the timed section. Ten calls warm the fixture, followed by 100 measured calls.
The median averages observations 50 and 51; p95 is observation 95 after sorting.
No timing threshold is asserted.

Hardware: Intel Core i9-9900K, x86-64 Linux, 8 cores / 16 logical CPUs.
Compiler: rustc 1.98.0 (88d9e12ae, 2026-08-18). These are wall-clock timings on
a shared desktop, without CPU pinning or competing track-map lock holders.
The validation pass also warms the snippet data between measurements.

Commands:

```sh
RUST_MIN_STACK=1073741824 cargo test -p livemix --lib measure_restate_lanes -- --ignored --nocapture
RUST_MIN_STACK=1073741824 cargo test --config 'profile.test.package.livemix.opt-level=3' -p livemix --lib measure_restate_lanes -- --ignored --nocapture
```

The second command optimizes the livemix package at level 3 while retaining the
test profile and its dependencies. It is not a release/LTO application build.
The default test-profile run provides a separate unoptimized comparison.

## Results

Times are microseconds per call. Both runs passed all publication checks in
all 12 fixtures. Each fixture has 100 measured calls, after ten warmup calls.

| Lanes | Snippets/lane | Total snippets | Optimized min | Optimized median | Optimized p95 | Optimized max | Unoptimized median |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 0 | 0 | 0.035 | 0.036 | 0.037 | 0.048 | 0.226 |
| 1 | 8 | 8 | 0.423 | 0.426 | 0.432 | 1.101 | 3.870 |
| 1 | 64 | 64 | 3.225 | 3.237 | 3.287 | 3.551 | 29.069 |
| 32 | 0 | 0 | 0.442 | 0.446 | 0.449 | 0.460 | 4.829 |
| 32 | 8 | 256 | 12.918 | 13.162 | 19.898 | 125.504 | 121.355 |
| 32 | 64 | 2048 | 102.961 | 104.111 | 147.492 | 213.932 | 958.491 |
| 128 | 0 | 0 | 1.740 | 1.751 | 1.760 | 1.949 | 19.174 |
| 128 | 8 | 1024 | 51.817 | 53.014 | 71.890 | 150.285 | 485.530 |
| 128 | 64 | 8192 | 413.776 | 432.947 | 853.534 | 950.656 | 3787.887 |
| 512 | 0 | 0 | 7.275 | 7.347 | 7.538 | 13.564 | 77.571 |
| 512 | 8 | 4096 | 209.877 | 213.541 | 278.994 | 338.981 | 1955.501 |
| 512 | 64 | 32768 | 1670.582 | 1766.813 | 2601.361 | 2865.378 | 16353.869 |

With the livemix package optimized, 128 lanes with eight snippets each took
53.014 microseconds at the median. The largest fixture, 512 lanes with 64
snippets each, took 1.767 milliseconds at the median and 2.601 milliseconds at
p95. These are costs per publication, not per note in an edited batch.
The smallest measurements approach timer overhead; shared-desktop scheduling
also produces outliers, so the displayed precision is not a portability claim.

## Interpretation and limits

The function traverses every lane and every completed snippet. Its work scales
with both counts, regardless of how many lanes use the edited recording. Even
empty lanes hash the changed global note revision and publish a new number.
Multi-part snippets can add work to derived snippet properties; this fixture
uses one part per snippet and does not measure that case.

The timed call includes uncontended mutex acquisition and release. It does not
measure lock wait under load, note-file rewriting, observer notifications,
browser latency, or the subsequent disk/audio passes. In particular, the store
restarts cursors and clears cached audio readers or MIDI takes when arrangement
numbers change. Those later costs are excluded, so this measurement cannot
establish the total cost of global invalidation.

These measurements do not authorize or implement per-recording invalidation.
Any proposal needs to weigh the observed cost and workload against the added
recording-to-track lookup and lock-order dependency, with separate measurement
of downstream cache invalidation if that is the suspected cost.
