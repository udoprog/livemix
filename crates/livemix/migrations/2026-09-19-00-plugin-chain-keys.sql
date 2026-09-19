-- Where a plugin's input reads when it is keyed off an earlier plugin in its
-- own chain rather than off a strip.
--
-- Beside the strip keys rather than in them, since a strip key's source is a
-- port and a foreign key to it. The source plugin is named by its identifier
-- and deliberately without a foreign key: a key whose source was removed stays
-- written, hears nothing, and says why, until somebody keys it again. The
-- loader checks that the source still runs before the plugin listening.
CREATE TABLE port_plugin_chain_keys (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_plugin INTEGER NOT NULL,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, input)
) STRICT;

CREATE TABLE bus_plugin_chain_keys (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_plugin INTEGER NOT NULL,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, input)
) STRICT;
