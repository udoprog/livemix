-- A plugin output delivering into a bus, the way the strip's own send reaches
-- one. Until now a tap named an output port and nothing else, so an effect on an
-- input channel could not feed a bus at all.
--
-- **Only an input port's chain has this table.** A bus takes its sources while
-- the cycle is mixing buses, which is after the input ports have been read and
-- at or before every other chain there is, so a tap raised anywhere else could
-- not reach a bus in the same cycle. There is deliberately no
-- `bus_plugin_bus_taps`.

CREATE TABLE port_plugin_bus_taps (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_bus INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_bus)
) STRICT;

CREATE INDEX port_plugin_bus_taps_to ON port_plugin_bus_taps (to_bus);
