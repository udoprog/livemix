# Plugin-editor chain meter scan cost

Measured on 2026-09-08 against main `1fc657cd`. This measures the extra
chain-boundary peak scans enabled by a plugin editor's output watch. No
production watch protocol or metering behavior is changed.

## Callers and locks

The plugin editor renders `PluginOutsWatch` in `components/plugins.rs`.
`components/meter.rs` registers `SetPluginOutViewRequest` and removes that view
when destroyed. Server `SharedState::set_plugin_out_view` updates
`plugin_out_views` under its mutex, releases the guard, then notifies clients.
`audio::control::Reconcile` forwards the event to the audio processor.

`Processor::set_plugin_out_view` updates its owned view map and calls
`refresh_taps`. That function enables plugin-port metering for the watched
plugin and chain metering for its host. `Inserts::set_chain_metered` sets both
the pre- and post-fader chain flags. There is no separate chain watch, so the
editor alone enables these flags even without a routing matrix open.

When an active insertion chain processes a block, `Chain::process` calls
`ChainMeters::read` before and after its slots. Each call scans every audio
channel with `audio_math::peak_abs` and attacks a local `PeakMeter`. These
scans acquire no model mutex and operate on audio-thread-owned blocks and
meters. Mixer port and bus processing gates chain processing on chain activity.
One active insertion means two boundary scans; two active insertions on the
host mean four. Multiple editor watches on the same host do not multiply the
boolean chain demand.

Later, `Processor::publish_meters` calls `Inserts::publish`, which combines the
pre/post levels and stores them in `AtomicChainMeters`. `GainSampler::work`
runs at a 16 ms interval. It gathers plugin meters and hosts under the plugins
mutex, releases that guard, then reads port and chain atomics under the ports
mutex, and bus and chain atomics under the buses mutex. These are separate lock
scopes. Its `chain_ends` helper uses `hosted.contains` and appends two atomic
readings; it does not scan sample blocks. Client fanout follows those scopes.
This sampler work is distinct from the two audio-boundary scans measured here.

## Method

The explicitly ignored `plugins::chain::measurement::measure_chain_end_scans`
test calls the production `ChainMeters::read` input/output pair directly.
It covers mono/stereo, 64/256/1024/8192-frame blocks, and one/two active chains:
16 fixtures. Setup allocates separate input/output blocks, with different
known peaks at their final samples. Every meter's left/right levels are checked
outside the timed section. `black_box` protects the reads from elimination.

Each timing observation batches eight simulated blocks, then divides elapsed
time by eight. Ten warmup observations precede 100 measured observations per
fixture. Median averages sorted observations 50 and 51; p95 is observation 95.
The reported distribution is of eight-block averages, not individual callback
latencies. No timing threshold is asserted.

Hardware: Intel Core i9-9900K, x86-64 Linux; rustc 1.98.0 (88d9e12ae,
2026-08-18). `peak_abs` selects AVX2 on this CPU. Measurements run on a shared
desktop without CPU pinning. Blocks are warm and reused, including between
the two simulated chains. These are costs of the scan pairs, including the
small probe loop and black-box overhead, not a measured watched/unwatched
difference for the complete plugin editor.

```sh
RUST_MIN_STACK=536870912 cargo test -p livemix --lib measure_chain_end_scans -- --ignored --nocapture
RUST_MIN_STACK=536870912 cargo test --config 'profile.test.package.livemix.opt-level=3' -p livemix --lib measure_chain_end_scans -- --ignored --nocapture
```

Both commands explicitly compile the probe. The second optimizes only the
livemix package in the test profile; dependencies retain their test settings.
It is not a release/LTO application build.

## Results

Microseconds per simulated audio block, including all listed active chains.
Both profiles passed all 16 fixtures and their meter-value checks.

| Channels | Frames | Active chains | Optimized min | Optimized median | Optimized p95 | Optimized max | Default median |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 64 | 1 | 0.028 | 0.028 | 0.028 | 0.028 | 0.605 |
| 1 | 64 | 2 | 0.053 | 0.053 | 0.054 | 0.054 | 1.205 |
| 1 | 256 | 1 | 0.073 | 0.074 | 0.074 | 0.077 | 1.805 |
| 1 | 256 | 2 | 0.144 | 0.145 | 0.145 | 0.146 | 3.602 |
| 1 | 1024 | 1 | 0.256 | 0.257 | 0.258 | 0.259 | 6.620 |
| 1 | 1024 | 2 | 0.512 | 0.514 | 0.516 | 1.331 | 13.257 |
| 1 | 8192 | 1 | 1.989 | 1.999 | 2.013 | 2.612 | 51.916 |
| 1 | 8192 | 2 | 3.993 | 4.022 | 4.782 | 5.629 | 104.497 |
| 2 | 64 | 1 | 0.051 | 0.051 | 0.051 | 0.052 | 1.183 |
| 2 | 64 | 2 | 0.099 | 0.100 | 0.100 | 0.108 | 2.364 |
| 2 | 256 | 1 | 0.143 | 0.144 | 0.145 | 0.150 | 3.595 |
| 2 | 256 | 2 | 0.284 | 0.286 | 0.287 | 1.050 | 7.165 |
| 2 | 1024 | 1 | 0.512 | 0.514 | 0.522 | 0.535 | 13.211 |
| 2 | 1024 | 2 | 1.033 | 1.039 | 1.056 | 1.379 | 26.719 |
| 2 | 8192 | 1 | 4.021 | 4.057 | 4.930 | 5.652 | 105.319 |
| 2 | 8192 | 2 | 8.071 | 8.131 | 8.827 | 10.093 | 217.418 |

For one active stereo insertion at 256 frames, the optimized median scan cost
was 0.144 microseconds. At 48 kHz, the block interval is 5333 microseconds,
so this isolated cost is about 0.0027% of that interval. This arithmetic is not
a measurement of full callback utilization. At 8192 frames with two active
stereo insertions, the median was 8.131 microseconds and p95 8.827 microseconds.
The sub-microsecond values include probe overhead and are hardware-dependent;
their displayed precision does not imply reproducibility to a nanosecond.

## Limits

Excluded work includes plugin DSP and plugin-port metering, watch reconciliation,
meter decay, atomic publication, the UI sampler's host search and collection,
client fanout, serialization and browser rendering. The probe does not measure
cold-cache behavior or concurrent atomic readers. It does not start a mixer or
exercise a browser. The existing
`a_chain_reads_both_its_ends_while_it_is_watched` test separately checks the
watch gate and distinct input/output meter publication through the mixer.

These measurements alone neither justify nor implement another watch protocol.
Such a decision needs the target workload and the cost of maintaining another
watch lifecycle as well as the scan cost.
