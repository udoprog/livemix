-- `recording_history` reached the base migration with no dated migration of its
-- own, so a desk older than the table never got it.
CREATE TABLE IF NOT EXISTS recording_history (
    id INTEGER PRIMARY KEY,
    recording_id INTEGER NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    action TEXT NOT NULL,
    outcome TEXT NOT NULL,
    detail TEXT
) STRICT;
