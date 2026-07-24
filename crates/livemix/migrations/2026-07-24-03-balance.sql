-- Balance: how a signal sits between the two channels it is delivered into.
--
-- Runs from -1 (fully left) through 0 (centred) to +1 (fully right), and only
-- means anything where there are two channels to sit between. Centre is the
-- balance that changes nothing, so existing ports and routes keep behaving
-- exactly as they did.
ALTER TABLE ports ADD COLUMN balance REAL NOT NULL DEFAULT 0.0;

-- A route carries its own balance rather than the bus it runs through: a bus is
-- a set of routes with individual faders, and balance belongs beside a fader.
ALTER TABLE bus_links ADD COLUMN balance REAL NOT NULL DEFAULT 0.0;
