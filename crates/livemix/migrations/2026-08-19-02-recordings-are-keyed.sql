-- Everything a recording is moves out of its row and into a keyed table beside
-- it, leaving an identifier alone. The same change `2026-08-19-01` made to the
-- takes, taken one step further because a recording is the one row here with
-- neither a foreign key nor anything queried by it; see the `recordings` table
-- in the base schema for the argument, and remember that the two have to agree
-- — a fresh database gets that one and an existing database gets this.
--
-- Copied and then dropped, in that order, so a failure part-way leaves the
-- values in both places rather than in neither.
--
-- The keys are spelled as `api::ConfigField` spells them, which is the one
-- place the schema and the wire could drift.
--
-- Nothing is written for a value that was at its default. `file` is the
-- exception that proves it: an empty name is a recording that cannot be played
-- and the loader has always dropped one, so a row with nothing in that column
-- is left with no key rather than with an empty one.
--
-- `IF NOT EXISTS` for the reason `2026-08-19-01` gives: the base schema
-- declares this table too, so a database built by it and then rewound to be
-- tested against this migration already has it.

CREATE TABLE IF NOT EXISTS recordings_config (
    recording_id INTEGER NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (recording_id, key)
) STRICT;

INSERT INTO recordings_config (recording_id, key, value)
SELECT id, 'file', file FROM recordings WHERE file != '';
INSERT INTO recordings_config (recording_id, key, value)
SELECT id, 'rate', rate FROM recordings WHERE rate != 0;
INSERT INTO recordings_config (recording_id, key, value)
SELECT id, 'channels', channels FROM recordings WHERE channels != 0;
INSERT INTO recordings_config (recording_id, key, value)
SELECT id, 'format', format FROM recordings WHERE format != 0;
INSERT INTO recordings_config (recording_id, key, value)
SELECT id, 'frames', frames FROM recordings WHERE frames != 0;
INSERT INTO recordings_config (recording_id, key, value)
SELECT id, 'started', started FROM recordings WHERE started != 0;

ALTER TABLE recordings DROP COLUMN file;
ALTER TABLE recordings DROP COLUMN rate;
ALTER TABLE recordings DROP COLUMN channels;
ALTER TABLE recordings DROP COLUMN format;
ALTER TABLE recordings DROP COLUMN frames;
ALTER TABLE recordings DROP COLUMN started;
