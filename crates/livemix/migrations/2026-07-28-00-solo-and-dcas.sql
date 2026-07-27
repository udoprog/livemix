-- Monitors, the solo cue, and DCAs.
--
-- Everything here is also spelled out in `0000-00-00-00-initial.sql`, which is
-- the whole of the current schema rather than the schema as it once was. An
-- empty database is built by that file alone and this one is recorded without
-- being run; a database that already holds a schema takes this route instead.
-- See `db::do_migrations`.

-- Where the solo cue is heard. Only meaningful on an output port.
ALTER TABLE ports ADD COLUMN monitor INTEGER NOT NULL DEFAULT 0;

-- A fader that carries no signal, only the strips assigned to it.
CREATE TABLE dcas (
    id INTEGER PRIMARY KEY,
    ord INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE dcas_config (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (dca_id, key)
) STRICT;

CREATE TABLE dca_targets (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    port_id INTEGER REFERENCES ports (id) ON DELETE CASCADE,
    bus_id INTEGER REFERENCES buses (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX dca_targets_dca ON dca_targets (dca_id);

-- A DCA is a fader, so it can be grouped with other faders like any strip.
ALTER TABLE control_targets
    ADD COLUMN dca_id INTEGER REFERENCES dcas (id) ON DELETE CASCADE;

-- `INSERT OR IGNORE`, because a database patched by hand may already have it and
-- a migration that fails on a row it was going to write anyway has done its job.
INSERT OR IGNORE INTO config (key, payload)
VALUES ('solo', '{"version":1,"insertion":"post-fx"}');
