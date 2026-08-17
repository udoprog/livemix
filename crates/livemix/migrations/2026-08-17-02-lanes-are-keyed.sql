-- Everything a lane is, apart from its two targets, moves out of its row and
-- into the keyed table beside it. The same change `2026-08-17-01` made to the
-- strips, for the same reason; see the `tracks` table in the base schema for
-- what is left and why, and remember that the two have to agree — a fresh
-- database gets that one and an existing database gets this.
--
-- Copied and then dropped, in that order, so a failure part-way leaves the
-- values in both places rather than in neither.
--
-- The keys are spelled as `api::ConfigField` spells them, which is why
-- `feed_insertion` becomes `feed-insertion`: a key crosses the wire and is read
-- by a browser, and this schema is the one place the two spellings could drift.
--
-- Nothing is written for a value that was at its default, because a missing row
-- reads back as the default.

INSERT INTO tracks_config (track_id, key, value)
SELECT id, 'ord', ord FROM tracks WHERE ord != 0;
INSERT INTO tracks_config (track_id, key, value)
SELECT id, 'insertion', insertion FROM tracks WHERE insertion != 0;
INSERT INTO tracks_config (track_id, key, value)
SELECT id, 'channels', channels FROM tracks WHERE channels != 0;
INSERT INTO tracks_config (track_id, key, value)
SELECT id, 'feed-insertion', feed_insertion FROM tracks WHERE feed_insertion != 0;
INSERT INTO tracks_config (track_id, key, value)
SELECT id, 'fold', fold FROM tracks WHERE fold != 0;
INSERT INTO tracks_config (track_id, key, value)
SELECT id, 'armed', armed FROM tracks WHERE armed != 0;
INSERT INTO tracks_config (track_id, key, value)
SELECT id, 'gain', gain FROM tracks WHERE gain != 1.0;

ALTER TABLE tracks DROP COLUMN ord;
ALTER TABLE tracks DROP COLUMN insertion;
ALTER TABLE tracks DROP COLUMN channels;
ALTER TABLE tracks DROP COLUMN feed_insertion;
ALTER TABLE tracks DROP COLUMN fold;
ALTER TABLE tracks DROP COLUMN armed;
ALTER TABLE tracks DROP COLUMN gain;
