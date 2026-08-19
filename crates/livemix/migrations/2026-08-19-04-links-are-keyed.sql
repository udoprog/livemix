-- Everything a link is, apart from the two things it joins, moves into a keyed
-- table beside it. The same change the strips, the lanes, the takes and the
-- recordings have already had; see the three tables in the base schema for what
-- is left and why, and remember that the two routes have to agree.
--
-- The pairs stay columned because they are foreign keys and both ends cascade,
-- which is the whole of what removing a strip does to its routes. A keyed table
-- naming a pair therefore carries the pair too, and cascades from it.
--
-- Copied and then dropped, in that order, so a failure part-way leaves the
-- values in both places rather than in neither. `json_quote` renders each column
-- as the JSON its keyed row holds, exactly as `2026-08-19-03` did.
--
-- Nothing is written for a value at its default: a missing key reads as one, and
-- for a link the defaults are a send that carries nothing, at unity, centred,
-- read where a send is read, folding nothing.
--
-- `IF NOT EXISTS` for the reason the migrations above it give: the base schema
-- declares these tables too, so a database built by it and then rewound to be
-- tested against this one already has them.

CREATE TABLE IF NOT EXISTS bus_input_link_config (
    bus_id INTEGER NOT NULL,
    from_port INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (bus_id, from_port, key),
    FOREIGN KEY (bus_id, from_port)
        REFERENCES bus_input_links (bus_id, from_port) ON DELETE CASCADE
) STRICT;

INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'enabled', json_quote(enabled) FROM bus_input_links WHERE enabled != 0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'gain', json_quote(gain) FROM bus_input_links WHERE gain != 1.0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'mute', json_quote(mute) FROM bus_input_links WHERE mute != 0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'solo', json_quote(solo) FROM bus_input_links WHERE solo != 0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'solo-safe', json_quote(solo_safe) FROM bus_input_links WHERE solo_safe != 0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'balance', json_quote(balance) FROM bus_input_links WHERE balance != 0.0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'analyze', json_quote(analyze) FROM bus_input_links WHERE analyze != 0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'meter', json_quote(meter) FROM bus_input_links WHERE meter != 0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'insertion', json_quote(insertion) FROM bus_input_links WHERE insertion != 0;
INSERT INTO bus_input_link_config (bus_id, from_port, key, value)
SELECT bus_id, from_port, 'channels', json_quote(channels) FROM bus_input_links WHERE channels != 0;

ALTER TABLE bus_input_links DROP COLUMN enabled;
ALTER TABLE bus_input_links DROP COLUMN gain;
ALTER TABLE bus_input_links DROP COLUMN mute;
ALTER TABLE bus_input_links DROP COLUMN solo;
ALTER TABLE bus_input_links DROP COLUMN solo_safe;
ALTER TABLE bus_input_links DROP COLUMN balance;
ALTER TABLE bus_input_links DROP COLUMN analyze;
ALTER TABLE bus_input_links DROP COLUMN meter;
ALTER TABLE bus_input_links DROP COLUMN insertion;
ALTER TABLE bus_input_links DROP COLUMN channels;

CREATE TABLE IF NOT EXISTS bus_output_link_config (
    bus_id INTEGER NOT NULL,
    to_port INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (bus_id, to_port, key),
    FOREIGN KEY (bus_id, to_port)
        REFERENCES bus_output_links (bus_id, to_port) ON DELETE CASCADE
) STRICT;

INSERT INTO bus_output_link_config (bus_id, to_port, key, value)
SELECT bus_id, to_port, 'channels', json_quote(channels) FROM bus_output_links WHERE channels != 0;

ALTER TABLE bus_output_links DROP COLUMN channels;

CREATE TABLE IF NOT EXISTS port_output_link_config (
    from_port INTEGER NOT NULL,
    to_port INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (from_port, to_port, key),
    FOREIGN KEY (from_port, to_port)
        REFERENCES port_output_links (from_port, to_port) ON DELETE CASCADE
) STRICT;

INSERT INTO port_output_link_config (from_port, to_port, key, value)
SELECT from_port, to_port, 'channels', json_quote(channels) FROM port_output_links WHERE channels != 0;
INSERT INTO port_output_link_config (from_port, to_port, key, value)
SELECT from_port, to_port, 'insertion', json_quote(insertion) FROM port_output_links WHERE insertion != 0;

ALTER TABLE port_output_links DROP COLUMN channels;
ALTER TABLE port_output_links DROP COLUMN insertion;
