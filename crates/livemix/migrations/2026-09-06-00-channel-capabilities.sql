INSERT INTO port_config (port_id, key, value)
SELECT id, 'midi-enabled', '1' FROM ports WHERE signal = 1
ON CONFLICT(port_id, key) DO UPDATE SET value = excluded.value;

INSERT INTO port_config (port_id, key, value)
SELECT id, 'kind', '3' FROM ports WHERE signal = 1
ON CONFLICT(port_id, key) DO UPDATE SET value = excluded.value;

ALTER TABLE ports DROP COLUMN signal;
