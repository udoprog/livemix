# PipeWire Pulse source-not-ready investigation

On 2026-09-21, PipeWire Pulse 1.6.9 logged repeated messages for Livemix's
aggregate client node:

```text
mod.protocol-pulse: 104: source not ready: sample:0 map:0 volume:0
```

The installed Livemix process was PID 6088, built from `b74783349351`. Its
PipeWire client was 103 and its aggregate node was 104. `pw-dump` reported
`node.name=livemix`, `media.class=Audio/Duplex`, `state=running`, and no node
parameters. This identifies the message as the aggregate node itself, neither
a monitor nor one of Livemix's strip devices. The node number is not stable;
the identity is its client PID and properties.

The local PipeWire source at `bf0937b42add651843647aa936b817ec740750b2`
explains the condition. `src/modules/module-protocol-pulse/manager.c` treats
`Audio/Duplex` as both a sink and a source. `collect.c` derives a Pulse device
from `EnumFormat`, `Format`, and `Props`, and `pulse-server.c` logs the message
when the derived sample spec, channel map, or volume is invalid. The aggregate
node deliberately has none of those device parameters, so Pulse reports all
three fields as zero. The same classification produces matching sink warnings.

The repeated messages are not a transient startup state. From 22:31:24 through
01:01:46, the boot journal contained 100869 source and 152994 sink failures for
the installed aggregate node. WirePlumber concurrently reported that node 104
had no usable format. This investigation did not establish an audible impact:
the Pulse response is rejected during enumeration, while the graph node remains
running.

The correction removes `media.class` from the aggregate node. It is a graph
container, not a Pulse source or sink. Strip nodes retain their device classes
and formats. Read-only `pw-dump` and `pactl` inspection of the installed desk
found `livemix.desktop` and `livemix.voip` as running `Audio/Sink` nodes and
`livemix.to-discord` as a running `Audio/Source`, each with `EnumFormat`,
`EnumPortConfig`, `PortConfig`, and `Props`; Pulse enumerated their ready
formats at 48 kHz.

For a bounded comparison, an isolated desk used its own XDG data, config,
state, cache, and SQLite database. Its fixed aggregate node was 165, with
`state=running`, `node.always-process=true`, no `media.class`, and no node
parameters. The old node 104 was the installed user desk, so this is a paired
old-live versus fixed-isolated comparison rather than two configurations of the
same desk. The read-only workload was:

```sh
for i in {1..20}; do
    pactl list sources short >/dev/null
    pactl list sinks short >/dev/null
done
```

It produced 21 source and 20 sink warnings for installed node 104, and zero
source or sink warnings for fixed node 165. The regression test
`audio::platform::pipewire::probe::the_mixer_requests_a_driver_even_without_native_links`
asserts that the aggregate properties contain no `media.class`; it fails if
`Audio/Duplex` is restored.

The fixed code also passed the ignored real-daemon probe
`a_virtual_instrument_moves_the_input_meter_without_native_links` under an
isolated XDG environment. It starts the backend without hardware or native
links and verifies virtual MIDI delivery, note release, MIDI meter movement,
and decay, covering the aggregate node's `node.always-process` cycle path.
It does not measure audible output or synth tails.
