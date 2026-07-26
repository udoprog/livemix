CREATE TABLE config (
    key TEXT PRIMARY KEY,
    payload TEXT NOT NULL CHECK (json_valid(payload))
) STRICT;

INSERT INTO config (key, payload)
VALUES ('layout', '{"version":1,"windows":[]}');

CREATE TABLE ports (
    id INTEGER PRIMARY KEY,
    direction INTEGER NOT NULL,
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
    meter INTEGER NOT NULL DEFAULT 0,
    kind INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE buses (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    ord INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    balance REAL NOT NULL DEFAULT 0.0,
    analyze INTEGER NOT NULL DEFAULT 0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    meter INTEGER NOT NULL DEFAULT 0,
    kind INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE bus_input_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    enabled INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    balance REAL NOT NULL DEFAULT 0.0,
    analyze INTEGER NOT NULL DEFAULT 0,
    meter INTEGER NOT NULL DEFAULT 0,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (bus_id, from_port)
) STRICT;

CREATE TABLE bus_output_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (bus_id, to_port)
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
    direction INTEGER NOT NULL,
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
    kind TEXT NOT NULL,
    insertion INTEGER NOT NULL DEFAULT 0,
    ord INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE INDEX port_plugins_port ON port_plugins (port_id);

CREATE TABLE port_plugin_settings (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (plugin_id, key)
) STRICT;

CREATE TABLE bus_plugins (
    id INTEGER PRIMARY KEY,
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    insertion INTEGER NOT NULL DEFAULT 0,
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
