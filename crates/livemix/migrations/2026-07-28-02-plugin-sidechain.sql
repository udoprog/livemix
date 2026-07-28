-- A dynamics plugin can now be keyed off another port.
--
-- The descriptors have declared a sidechain input since the plugins were
-- written, and the audio path has handled one all along; what was missing was
-- any way to say where it comes from. This is that.
--
-- A table rather than a column on the plugin, because a sidechain is a *link*
-- and carries what every other link here carries: a source, the point on that
-- source it is tapped at, and the channel map folding one onto the other. Only
-- the first of those is a port identifier, and a row that has to answer three
-- questions is a row of its own. It is shaped like `bus_input_links` for that
-- reason, and read the same way.
--
-- One row per plugin, since a plugin has one detector: a link either exists or
-- it does not, and unkeying is deleting the row rather than writing a sentinel
-- into it. Both source and plugin cascade, so a port that goes away takes the
-- links that named it with it.
CREATE TABLE port_plugin_sidechains (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id)
) STRICT;

CREATE INDEX port_plugin_sidechains_source ON port_plugin_sidechains (source_port);

CREATE TABLE bus_plugin_sidechains (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id)
) STRICT;

CREATE INDEX bus_plugin_sidechains_source ON bus_plugin_sidechains (source_port);
