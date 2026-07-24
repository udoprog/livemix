-- Plugin chains: builtin processing inserted before or after a fader.
--
-- There is one pair of tables per kind of host rather than one table with a
-- discriminant and nullable foreign keys. Every reference is then a real
-- foreign key that cascades on its own, and — more to the point — a settings
-- table can only have an enforceable foreign key to one parent, so a shared one
-- could not exist at all.
--
-- The two pairs are deliberately identical in shape. Anything true of a port
-- chain is true of a bus chain, and the duplication is what keeps that visible.

CREATE TABLE port_plugins (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    -- Plugin identity, e.g. 'builtin:eq'. Text rather than a discriminant so the
    -- database says what a row is without a table to consult.
    kind TEXT NOT NULL,
    -- Which of the host's two chains this sits in: 1 = pre-fader, 2 = post-fader.
    insertion INTEGER NOT NULL DEFAULT 1,
    -- Position within that chain.
    ord INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE INDEX port_plugins_port ON port_plugins (port_id);

CREATE TABLE port_plugin_settings (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    -- ANY keeps a value's storage class instead of applying an affinity to it,
    -- so a toggle or a filter type stays an integer and reads back as one. What
    -- an integer means is the plugin's parameter descriptor's business, not the
    -- schema's.
    value ANY NOT NULL,
    PRIMARY KEY (plugin_id, key)
) STRICT;

CREATE TABLE bus_plugins (
    id INTEGER PRIMARY KEY,
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    insertion INTEGER NOT NULL DEFAULT 1,
    ord INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE INDEX bus_plugins_bus ON bus_plugins (bus_id);

CREATE TABLE bus_plugin_settings (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (plugin_id, key)
) STRICT;
