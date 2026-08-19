-- Everything a take is, apart from the two rows it names, moves out of its row
-- and into a keyed table beside it. The same change `2026-08-17-01` made to the
-- strips and `2026-08-17-02` to the lanes, for the same reason; see the
-- `snippets` table in the base schema for what is left and why, and remember
-- that the two have to agree — a fresh database gets that one and an existing
-- database gets this.
--
-- Copied and then dropped, in that order, so a failure part-way leaves the
-- values in both places rather than in neither.
--
-- The keys are spelled as `api::ConfigField` spells them, which is the one
-- place the schema and the wire could drift.
--
-- Nothing is written for a value that was at its default, because a missing row
-- reads back as the default: a take at nothing, of no length, at the bottom of
-- the stack, playing.

-- The table this migration fills is declared by the base schema as well, which
-- is what makes `IF NOT EXISTS` worth having rather than sloppy: unlike the
-- strips and the lanes, whose keyed tables an earlier migration had already
-- built, a database old enough to reach this one has never had this table —
-- and a database built by the base schema and then rewound to be *tested*
-- against this one already has it. See `db::tests` for that rewind.
CREATE TABLE IF NOT EXISTS snippets_config (
    snippet_id INTEGER NOT NULL REFERENCES snippets (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (snippet_id, key)
) STRICT;

INSERT INTO snippets_config (snippet_id, key, value)
SELECT id, 'at', at FROM snippets WHERE at != 0;
INSERT INTO snippets_config (snippet_id, key, value)
SELECT id, 'offset', offset FROM snippets WHERE offset != 0;
INSERT INTO snippets_config (snippet_id, key, value)
SELECT id, 'len', len FROM snippets WHERE len != 0;
INSERT INTO snippets_config (snippet_id, key, value)
SELECT id, 'ord', ord FROM snippets WHERE ord != 0;
INSERT INTO snippets_config (snippet_id, key, value)
SELECT id, 'mute', muted FROM snippets WHERE muted != 0;

ALTER TABLE snippets DROP COLUMN at;
ALTER TABLE snippets DROP COLUMN offset;
ALTER TABLE snippets DROP COLUMN len;
ALTER TABLE snippets DROP COLUMN ord;
ALTER TABLE snippets DROP COLUMN muted;
