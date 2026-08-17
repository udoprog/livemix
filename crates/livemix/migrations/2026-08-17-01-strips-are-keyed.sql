-- Everything a port, a bus or a DCA *is* moves out of its row and into the keyed
-- table beside it. See the `ports` table in the base schema for what is left and
-- why; the two have to agree, because a fresh database gets that one and an
-- existing database gets this.
--
-- Copied and then dropped, in that order, so a failure part-way leaves the
-- values in both places rather than in neither. `ALTER TABLE ... DROP COLUMN`
-- needs SQLite 3.35, which is well behind what livemix bundles.
--
-- The keys are spelled as `api::ConfigField` spells them, which is why
-- `solo_safe` becomes `solo-safe`: a key crosses the wire and is read by a
-- browser, and this schema is the one place the two spellings could drift.
--
-- Nothing is written for a value that was at its default, because nothing has
-- to be: a missing row reads back as the default, which is the rule every keyed
-- table here already follows. It is also what keeps a mixer nobody has touched
-- from acquiring a dozen rows per strip saying so.

INSERT INTO ports_config (port_id, key, value)
SELECT id, 'ord', ord FROM ports WHERE ord != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'kind', kind FROM ports WHERE kind != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'trim', trim FROM ports WHERE trim != 1.0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'polarity', polarity FROM ports WHERE polarity != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'gain', gain FROM ports WHERE gain != 1.0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'mute', mute FROM ports WHERE mute != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'solo', solo FROM ports WHERE solo != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'solo-safe', solo_safe FROM ports WHERE solo_safe != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'balance', balance FROM ports WHERE balance != 0.0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'analyze', analyze FROM ports WHERE analyze != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'meter', meter FROM ports WHERE meter != 0;
INSERT INTO ports_config (port_id, key, value)
SELECT id, 'monitor', monitor FROM ports WHERE monitor != 0;

ALTER TABLE ports DROP COLUMN ord;
ALTER TABLE ports DROP COLUMN kind;
ALTER TABLE ports DROP COLUMN trim;
ALTER TABLE ports DROP COLUMN polarity;
ALTER TABLE ports DROP COLUMN gain;
ALTER TABLE ports DROP COLUMN mute;
ALTER TABLE ports DROP COLUMN solo;
ALTER TABLE ports DROP COLUMN solo_safe;
ALTER TABLE ports DROP COLUMN balance;
ALTER TABLE ports DROP COLUMN analyze;
ALTER TABLE ports DROP COLUMN meter;
ALTER TABLE ports DROP COLUMN monitor;

INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'ord', ord FROM buses WHERE ord != 0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'kind', kind FROM buses WHERE kind != 0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'gain', gain FROM buses WHERE gain != 1.0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'mute', mute FROM buses WHERE mute != 0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'solo', solo FROM buses WHERE solo != 0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'solo-safe', solo_safe FROM buses WHERE solo_safe != 0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'balance', balance FROM buses WHERE balance != 0.0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'analyze', analyze FROM buses WHERE analyze != 0;
INSERT INTO buses_config (bus_id, key, value)
SELECT id, 'meter', meter FROM buses WHERE meter != 0;

ALTER TABLE buses DROP COLUMN ord;
ALTER TABLE buses DROP COLUMN kind;
ALTER TABLE buses DROP COLUMN gain;
ALTER TABLE buses DROP COLUMN mute;
ALTER TABLE buses DROP COLUMN solo;
ALTER TABLE buses DROP COLUMN solo_safe;
ALTER TABLE buses DROP COLUMN balance;
ALTER TABLE buses DROP COLUMN analyze;
ALTER TABLE buses DROP COLUMN meter;

INSERT INTO dcas_config (dca_id, key, value)
SELECT id, 'ord', ord FROM dcas WHERE ord != 0;
INSERT INTO dcas_config (dca_id, key, value)
SELECT id, 'gain', gain FROM dcas WHERE gain != 1.0;
INSERT INTO dcas_config (dca_id, key, value)
SELECT id, 'mute', mute FROM dcas WHERE mute != 0;
INSERT INTO dcas_config (dca_id, key, value)
SELECT id, 'solo', solo FROM dcas WHERE solo != 0;
INSERT INTO dcas_config (dca_id, key, value)
SELECT id, 'solo-safe', solo_safe FROM dcas WHERE solo_safe != 0;

ALTER TABLE dcas DROP COLUMN ord;
ALTER TABLE dcas DROP COLUMN gain;
ALTER TABLE dcas DROP COLUMN mute;
ALTER TABLE dcas DROP COLUMN solo;
ALTER TABLE dcas DROP COLUMN solo_safe;
