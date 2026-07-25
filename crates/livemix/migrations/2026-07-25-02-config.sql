-- Application-level configuration that does not belong to an audio object.
--
-- Payloads are JSON so new view configuration can be added without growing the
-- relational mixer schema for every browser-facing preference.
CREATE TABLE config (
    key TEXT PRIMARY KEY,
    payload TEXT NOT NULL CHECK (json_valid(payload))
) STRICT;

INSERT INTO config (key, payload)
VALUES ('layout', '{"version":1,"windows":[]}');
