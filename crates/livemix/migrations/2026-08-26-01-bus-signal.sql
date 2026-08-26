-- What a bus carries: audio, or MIDI. The other half of
-- `2026-08-26-00-port-signal.sql`, and it is here rather than there because the
-- port-to-port path was worth committing and testing on its own first.
--
-- A MIDI bus is a merge point, which is what a bus already is with the summing
-- taken out: several sources into one destination, in the order they happened.
--
-- `DEFAULT 0` is audio, which is what every bus in an existing database is, so
-- this rewrites nothing and needs no backfill.
ALTER TABLE buses ADD COLUMN signal INTEGER NOT NULL DEFAULT 0;
