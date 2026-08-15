-- Split a take from the recording it plays.
--
-- `snippets` carried the file, its rate and its channel count inline, which
-- meant every take that named one recording carried its own copy of all three —
-- and after a cut that is two takes, after a copy three. What is true of a
-- *file* is now written down once.
--
-- The reason it had to change rather than merely wanting to: there was nowhere
-- to record how long a recording is. A take can only be pulled out as far as
-- there is audio behind it, so resizing one had nothing to be bounded by short
-- of opening the file on every drag.
CREATE TABLE recordings (
    id INTEGER PRIMARY KEY,
    file TEXT NOT NULL,
    rate INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    frames INTEGER NOT NULL DEFAULT 0,
    started INTEGER NOT NULL DEFAULT 0
) STRICT;

-- One recording per file already named, taking the rate and the width from the
-- takes that named it. `rowid` for the identifier, which is what
-- `INTEGER PRIMARY KEY` hands out anyway.
--
-- `frames` is the far end of the furthest take over it, which is the best answer
-- available from here: the file may be longer, and the first thing that opens it
-- will say so. It is never *shorter* than this, so a resize bounded by it can
-- only be too cautious — which is the safe way round to be wrong.
INSERT INTO recordings (file, rate, channels, frames, started)
SELECT file, MAX(rate), MAX(channels), MAX(offset + len), 0
FROM snippets
GROUP BY file;

CREATE TABLE snippets_new (
    id INTEGER PRIMARY KEY,
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    recording_id INTEGER NOT NULL REFERENCES recordings (id),
    at INTEGER NOT NULL DEFAULT 0,
    offset INTEGER NOT NULL DEFAULT 0,
    len INTEGER NOT NULL DEFAULT 0,
    ord INTEGER NOT NULL DEFAULT 0
) STRICT;

INSERT INTO snippets_new (id, track_id, recording_id, at, offset, len, ord)
SELECT s.id, s.track_id, r.id, s.at, s.offset, s.len, s.ord
FROM snippets s
JOIN recordings r ON r.file = s.file;

DROP TABLE snippets;

ALTER TABLE snippets_new RENAME TO snippets;

CREATE INDEX snippets_track ON snippets (track_id);

CREATE INDEX snippets_recording ON snippets (recording_id);
