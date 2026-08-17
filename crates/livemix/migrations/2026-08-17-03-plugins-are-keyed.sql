-- Where a plugin stands in its chain moves out of its row and into the settings
-- table beside it, which is the same change `2026-08-17-01` made to the strips.
-- See the `port_plugins` table in the base schema for what is left, why `kind`
-- stays, and why the four keys cannot collide with a parameter; the two have to
-- agree, because a fresh database gets that one and an existing database gets
-- this.
--
-- Copied and then dropped, in that order, so a failure part-way leaves the
-- values in both places rather than in neither.
--
-- `enabled` defaults to `1` here rather than to `0`, unlike everything else
-- carried across: a plugin nobody has bypassed is running, so the row worth
-- writing is the one that says it is *not*.

INSERT INTO port_plugin_settings (plugin_id, key, value)
SELECT id, 'insertion', insertion FROM port_plugins WHERE insertion != 0;
INSERT INTO port_plugin_settings (plugin_id, key, value)
SELECT id, 'ord', ord FROM port_plugins WHERE ord != 0;
INSERT INTO port_plugin_settings (plugin_id, key, value)
SELECT id, 'enabled', enabled FROM port_plugins WHERE enabled != 1;
INSERT INTO port_plugin_settings (plugin_id, key, value)
SELECT id, 'output', output FROM port_plugins WHERE output != 0;

ALTER TABLE port_plugins DROP COLUMN insertion;
ALTER TABLE port_plugins DROP COLUMN ord;
ALTER TABLE port_plugins DROP COLUMN enabled;
ALTER TABLE port_plugins DROP COLUMN output;

INSERT INTO bus_plugin_settings (plugin_id, key, value)
SELECT id, 'insertion', insertion FROM bus_plugins WHERE insertion != 0;
INSERT INTO bus_plugin_settings (plugin_id, key, value)
SELECT id, 'ord', ord FROM bus_plugins WHERE ord != 0;
INSERT INTO bus_plugin_settings (plugin_id, key, value)
SELECT id, 'enabled', enabled FROM bus_plugins WHERE enabled != 1;
INSERT INTO bus_plugin_settings (plugin_id, key, value)
SELECT id, 'output', output FROM bus_plugins WHERE output != 0;

ALTER TABLE bus_plugins DROP COLUMN insertion;
ALTER TABLE bus_plugins DROP COLUMN ord;
ALTER TABLE bus_plugins DROP COLUMN enabled;
ALTER TABLE bus_plugins DROP COLUMN output;
