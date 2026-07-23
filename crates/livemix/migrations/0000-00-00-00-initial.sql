CREATE TABLE ports (
    id INTEGER PRIMARY KEY,
    direction TEXT NOT NULL,
    ord INTEGER NOT NULL DEFAULT 0,
    channel TEXT NOT NULL DEFAULT 'UNKNOWN',
    color TEXT NOT NULL DEFAULT '#000000',
    name TEXT NOT NULL DEFAULT '',
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    analyze INTEGER NOT NULL DEFAULT 0,
    -- Where the meter (and analyzer) taps its signal: 0 = Unknown, 1 = pre-fader,
    -- 2 = post-fader. Both Unknown and post-fader behave as post-fader.
    meter INTEGER NOT NULL DEFAULT 2
) STRICT;

CREATE TABLE buses (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    ord INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    analyze INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE bus_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    enabled INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    -- Where the link's meter (and analyzer) taps its signal (see `ports.meter`).
    meter INTEGER NOT NULL DEFAULT 2,
    -- Where the route injects the source signal, relative to the source fader:
    -- 0 = Unknown, 1 = pre-fader, 2 = post-fader.
    insertion INTEGER NOT NULL DEFAULT 2,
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
    enabled INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE INDEX graph_links_port ON graph_links (port_id);
