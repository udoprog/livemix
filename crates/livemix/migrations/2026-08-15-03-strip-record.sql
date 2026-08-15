-- A strip's record button is a proxy for the lanes tapping it, so it has no
-- state of its own.
--
-- It stood for "anything on this channel is armed": pressing it arms every lane
-- on the strip and makes one if there are none, and it is lit while any of them
-- is armed. That is derived from the lanes, and a derived value with a column
-- behind it is a cache — one that could be made to disagree with what it caches.
-- A row saying a channel was armed with no armed lane under it recorded nothing
-- and said nothing about why, because capture read both and anded them.
--
-- Nothing is migrated forward. The value is recomputed from `tracks.armed` at
-- load, which is where it now comes from at every other moment too.
ALTER TABLE ports DROP COLUMN record;

ALTER TABLE buses DROP COLUMN record;
