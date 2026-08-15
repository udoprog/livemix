-- Recording tracks, and the snippets they hold.
--
-- The same change `0000-00-00-00-initial.sql` now declares outright, carried
-- here for databases that already exist. Only one of the two ever runs against
-- any given database: a fresh one is built by the base schema alone and this is
-- recorded without being run, which is why the base schema can be edited in
-- place and still read as the definition of the model.
--
-- See the base schema for what each of these is and why it is shaped this way.

ALTER TABLE ports ADD COLUMN record INTEGER NOT NULL DEFAULT 0;

ALTER TABLE buses ADD COLUMN record INTEGER NOT NULL DEFAULT 0;

CREATE TABLE tracks (
    id INTEGER PRIMARY KEY,
    ord INTEGER NOT NULL DEFAULT 0,
    kind INTEGER NOT NULL,
    port_id INTEGER REFERENCES ports (id) ON DELETE CASCADE,
    bus_id INTEGER REFERENCES buses (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    armed INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX tracks_port ON tracks (port_id);

CREATE INDEX tracks_bus ON tracks (bus_id);

CREATE TABLE tracks_config (
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (track_id, key)
) STRICT;

CREATE TABLE snippets (
    id INTEGER PRIMARY KEY,
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    file TEXT NOT NULL,
    at INTEGER NOT NULL DEFAULT 0,
    offset INTEGER NOT NULL DEFAULT 0,
    len INTEGER NOT NULL DEFAULT 0,
    rate INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX snippets_track ON snippets (track_id);
