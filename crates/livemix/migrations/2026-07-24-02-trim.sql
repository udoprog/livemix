-- Input trim: a gain applied at the head of an input port's channel strip,
-- ahead of its meter, its fader and every route it feeds.
--
-- Stored as a linear gain like every other gain in the schema. Unity is the
-- trim that changes nothing, so existing ports keep behaving exactly as they
-- did. Only input ports apply it.
ALTER TABLE ports ADD COLUMN trim REAL NOT NULL DEFAULT 1.0;
