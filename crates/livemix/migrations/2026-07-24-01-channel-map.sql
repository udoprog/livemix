-- Which channels of a route's source feed which channels of the bus it runs
-- through, as a bitmask (see `api::ChannelMap`).
--
-- Zero is the unset map: the natural fold for whatever layouts are in play
-- applies, which is exactly how every existing route already behaves.
ALTER TABLE bus_links ADD COLUMN channels INTEGER NOT NULL DEFAULT 0;
