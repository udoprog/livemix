-- Balance: how a stereo target's signal sits between its two channels.
--
-- Runs from -1 (fully left) through 0 (centred) to +1 (fully right), and only
-- means anything for a stereo layout. Centre is the balance that changes
-- nothing, so existing ports and buses keep behaving exactly as they did.
ALTER TABLE ports ADD COLUMN balance REAL NOT NULL DEFAULT 0.0;

ALTER TABLE buses ADD COLUMN balance REAL NOT NULL DEFAULT 0.0;
