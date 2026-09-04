-- A plugin's inputs are all keyable, and its place in the chain is a mask per
-- side rather than one output and one switch.
--
-- The sidechain tables held one row per plugin because a detector was the only
-- input anything could be routed into. Every input can be now, so the row is
-- keyed by the input too, and the stored keys are dropped rather than moved:
-- there is only ever one of them per plugin and re-keying a detector is one
-- press.
DROP TABLE port_plugin_sidechains;

DROP TABLE bus_plugin_sidechains;

CREATE TABLE port_plugin_keys (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, input)
) STRICT;

CREATE INDEX port_plugin_keys_source ON port_plugin_keys (source_port);

CREATE TABLE bus_plugin_keys (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, input)
) STRICT;

CREATE INDEX bus_plugin_keys_source ON bus_plugin_keys (source_port);

DELETE FROM port_plugin_config WHERE key IN ('output', 'in-chain');

DELETE FROM bus_plugin_config WHERE key IN ('output', 'in-chain');
