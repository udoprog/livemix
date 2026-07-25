CREATE TABLE config (
    key TEXT PRIMARY KEY,
    payload TEXT NOT NULL CHECK (json_valid(payload))
) STRICT;

INSERT INTO config (key, payload)
VALUES ('layout', '{"version":1,"windows":[]}');

CREATE TABLE ports (
    id INTEGER PRIMARY KEY,
    direction TEXT NOT NULL,
    ord INTEGER NOT NULL DEFAULT 0,
    channel TEXT NOT NULL DEFAULT 'UNKNOWN',
    color TEXT NOT NULL DEFAULT '#000000',
    name TEXT NOT NULL DEFAULT '',
    trim REAL NOT NULL DEFAULT 1.0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    balance REAL NOT NULL DEFAULT 0.0,
    analyze INTEGER NOT NULL DEFAULT 0,
    -- Where the meter (and analyzer) taps its signal: 0 = Unknown, 1 =
    -- pre-fader, 2 = post-fader. Both Unknown and post-fader behave as
    -- post-fader.
    meter INTEGER NOT NULL DEFAULT 2,
    kind INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE buses (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    ord INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    analyze INTEGER NOT NULL DEFAULT 0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    meter INTEGER NOT NULL DEFAULT 2,
    kind INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE bus_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    enabled INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    balance REAL NOT NULL DEFAULT 0.0,
    -- Where the link's meter (and analyzer) taps its signal (see
    -- `ports.meter`).
    meter INTEGER NOT NULL DEFAULT 2,
    -- Where the route injects the source signal, relative to the source fader:
    -- 0 = Unknown, 1 = pre-fader, 2 = post-fader.
    insertion INTEGER NOT NULL DEFAULT 2,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (bus_id, from_port, to_port)
) STRICT;

CREATE TABLE control_groups (
    id INTEGER PRIMARY KEY
) STRICT;

CREATE TABLE control_targets (
    group_id INTEGER NOT NULL REFERENCES control_groups (id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    port_id INTEGER REFERENCES ports (id) ON DELETE CASCADE,
    bus_id INTEGER REFERENCES buses (id) ON DELETE CASCADE,
    from_port INTEGER REFERENCES ports (id) ON DELETE CASCADE,
    to_port INTEGER REFERENCES ports (id) ON DELETE CASCADE
) STRICT;

CREATE TABLE graph_links (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    direction TEXT NOT NULL,
    node_name TEXT NOT NULL,
    port_name TEXT NOT NULL,
    object_path TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    channel INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX graph_links_port ON graph_links (port_id);

CREATE TABLE port_plugins (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    -- Plugin identity, e.g. 'builtin:eq'. Text rather than a discriminant so
    -- the database says what a row is without a table to consult.
    kind TEXT NOT NULL,
    -- Which of the host's two chains this sits in: 1 = pre-fader, 2 =
    -- post-fader.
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
