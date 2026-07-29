-- Sidechain routing now has an output side.
--
-- The descriptors have declared auxiliary outputs since the reverb was written
-- -- a dry and a wet, either of which is what a send is actually made of -- and
-- the audio path has carried an `Outs` for them all along. What was missing was
-- any way to say where one goes. This is that, plus the other question a second
-- output raises the moment it exists: which of them carries on down the chain.
--
-- `output` on a plugin row is the second. `0` is the main output, which is both
-- the default and the "never written" sentinel, and here they mean the same
-- thing, so an existing row needs nothing said about it.
ALTER TABLE port_plugins ADD COLUMN output INTEGER NOT NULL DEFAULT 0;
ALTER TABLE bus_plugins ADD COLUMN output INTEGER NOT NULL DEFAULT 0;

-- The first. Deliberately not shaped like `*_plugin_sidechains`: a detector has
-- one input, so a key is one row per plugin and making a second breaks the
-- first; an output is a source like any other here, so it may feed as many
-- destinations as it is pointed at, and the key is the output *and* the port.
--
-- A destination is always an output port. Both ends cascade, so a port that goes
-- away takes the taps aimed at it with it, exactly as `bus_output_links` does.
CREATE TABLE port_plugin_taps (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_port)
) STRICT;

CREATE INDEX port_plugin_taps_to ON port_plugin_taps (to_port);

CREATE TABLE bus_plugin_taps (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_port)
) STRICT;

CREATE INDEX bus_plugin_taps_to ON bus_plugin_taps (to_port);
