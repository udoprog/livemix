-- Every keyed table is `<thing>_config`, singular, and holds JSON.
--
-- Three changes that are one change, because they are all the same table being
-- rebuilt: the plural names go singular, the two `*_plugin_settings` tables
-- stop being the only ones called something else, and every value column stops
-- being `ANY`. A database livemix wrote is now readable by anything that reads
-- JSON, rather than only by something that knows which storage class each key
-- was written with.
--
-- `json_quote` is what makes the conversion a `SELECT`: it turns an integer
-- into `3`, a real into `0.5` and text into `"main"`, which is exactly what
-- `api::ConfigValue::to_json` writes and what `json_valid` accepts.
--
-- Each table is created, filled and the old one dropped — a rename cannot
-- change a column's type, and the names differ anyway.

CREATE TABLE port_config (
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (port_id, key)
) STRICT;

INSERT INTO port_config (port_id, key, value)
SELECT port_id, key, json_quote(value) FROM ports_config;

DROP TABLE ports_config;

CREATE TABLE bus_config (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (bus_id, key)
) STRICT;

INSERT INTO bus_config (bus_id, key, value)
SELECT bus_id, key, json_quote(value) FROM buses_config;

DROP TABLE buses_config;

CREATE TABLE dca_config (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (dca_id, key)
) STRICT;

INSERT INTO dca_config (dca_id, key, value)
SELECT dca_id, key, json_quote(value) FROM dcas_config;

DROP TABLE dcas_config;

CREATE TABLE track_config (
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (track_id, key)
) STRICT;

INSERT INTO track_config (track_id, key, value)
SELECT track_id, key, json_quote(value) FROM tracks_config;

DROP TABLE tracks_config;

CREATE TABLE snippet_config (
    snippet_id INTEGER NOT NULL REFERENCES snippets (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (snippet_id, key)
) STRICT;

INSERT INTO snippet_config (snippet_id, key, value)
SELECT snippet_id, key, json_quote(value) FROM snippets_config;

DROP TABLE snippets_config;

CREATE TABLE recording_config (
    recording_id INTEGER NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (recording_id, key)
) STRICT;

INSERT INTO recording_config (recording_id, key, value)
SELECT recording_id, key, json_quote(value) FROM recordings_config;

DROP TABLE recordings_config;

CREATE TABLE port_plugin_config (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (plugin_id, key)
) STRICT;

INSERT INTO port_plugin_config (plugin_id, key, value)
SELECT plugin_id, key, json_quote(value) FROM port_plugin_settings;

DROP TABLE port_plugin_settings;

CREATE TABLE bus_plugin_config (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (plugin_id, key)
) STRICT;

INSERT INTO bus_plugin_config (plugin_id, key, value)
SELECT plugin_id, key, json_quote(value) FROM bus_plugin_settings;

DROP TABLE bus_plugin_settings;

-- The two session tables become one.
--
-- They were `sessions_config` (a session's name and colours, keyed like a
-- strip's) and `session_config` (the JSON settings it keeps to itself), and
-- singularising the first lands it on the second. Merged rather than renamed
-- around, because with both columns holding JSON there is nothing left to tell
-- the two tables apart *as tables*: what a row is, is decided by its key —
-- `ConfigField::SESSION` is the session's own, everything else is a payload —
-- which is the same arrangement a plugin's position already shares with its
-- parameters.
--
-- The payloads are already JSON and are copied verbatim; the name and colours
-- go through `json_quote` like every other keyed value.

CREATE TABLE session_config_new (
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (session_id, key)
) STRICT;

INSERT INTO session_config_new (session_id, key, value)
SELECT session_id, key, json_quote(value) FROM sessions_config;

INSERT INTO session_config_new (session_id, key, value)
SELECT session_id, key, payload FROM session_config;

DROP TABLE sessions_config;
DROP TABLE session_config;

ALTER TABLE session_config_new RENAME TO session_config;

-- And the global settings table, whose column was already JSON under another
-- name. One word for one thing, so that the two halves of the same idea are not
-- read as two.

CREATE TABLE config_new (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (json_valid(value))
) STRICT;

INSERT INTO config_new (key, value) SELECT key, payload FROM config;

DROP TABLE config;

ALTER TABLE config_new RENAME TO config;
