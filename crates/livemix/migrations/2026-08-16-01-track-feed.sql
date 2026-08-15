-- Where a lane plays back, when that is not where it taps, and what it does with
-- a take that does not fit there. See the `tracks` table in the base schema for
-- what each of these means; the two have to agree, because a fresh database gets
-- that one and an existing database gets this.
--
-- Added rather than rebuilt: every column is nullable or defaulted, so an
-- existing lane reads as one with no feed that refuses a take it cannot play,
-- which is exactly what every lane did before this existed.
ALTER TABLE tracks ADD COLUMN feed_kind INTEGER NOT NULL DEFAULT 0;

ALTER TABLE tracks ADD COLUMN feed_port_id INTEGER REFERENCES ports (id) ON DELETE SET NULL;

ALTER TABLE tracks ADD COLUMN feed_bus_id INTEGER REFERENCES buses (id) ON DELETE SET NULL;

ALTER TABLE tracks ADD COLUMN feed_insertion INTEGER NOT NULL DEFAULT 0;

ALTER TABLE tracks ADD COLUMN fold INTEGER NOT NULL DEFAULT 0;

CREATE INDEX tracks_feed_port ON tracks (feed_port_id);

CREATE INDEX tracks_feed_bus ON tracks (feed_bus_id);
