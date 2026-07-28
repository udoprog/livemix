-- Things livemix worked out and would rather not work out again.
--
-- The first of them is the DSP timing history: an hour of one-second windows,
-- which is a diagnostic worth keeping across a restart. A graph that glitches
-- every twenty minutes is invisible to a panel that starts empty each time
-- livemix is launched, and that is exactly the fault hardest to catch.
--
-- Not settings. Nothing in here is chosen by anybody, and losing the whole table
-- costs a restart its history and nothing else — which is why there is no
-- `json_valid` check and nothing seeded into it, unlike `config`.
--
-- `value ANY` rather than `BLOB`, so what a row holds depends on its key: the
-- history is a `musli::storage` blob, and a key added later may be an integer or
-- a string without needing a column of its own. The keys are the same closed
-- `ConfigField` set the rest of the keyed tables use.
CREATE TABLE cache (
    key TEXT PRIMARY KEY,
    value ANY NOT NULL
) STRICT;
