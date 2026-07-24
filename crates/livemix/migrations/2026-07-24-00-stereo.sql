-- Stereo support: ports and buses gain a channel layout, and a graph link
-- records which channel of its livemix port it attaches to.
--
-- `kind` is 0 = Unknown, 1 = mono, 2 = stereo; both Unknown and mono are one
-- channel at runtime, so existing rows default to mono and keep behaving
-- exactly as they did.
ALTER TABLE ports ADD COLUMN kind INTEGER NOT NULL DEFAULT 1;

ALTER TABLE buses ADD COLUMN kind INTEGER NOT NULL DEFAULT 1;

-- Which channel of the livemix port the link attaches to. Every existing link
-- targets a mono port, so channel 0 is the only possibility.
ALTER TABLE graph_links ADD COLUMN channel INTEGER NOT NULL DEFAULT 0;
