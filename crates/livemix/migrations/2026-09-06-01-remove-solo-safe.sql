DELETE FROM port_config WHERE key = 'solo-safe';
DELETE FROM bus_config WHERE key = 'solo-safe';
DELETE FROM dca_config WHERE key = 'solo-safe';
DELETE FROM bus_input_link_config WHERE key = 'solo-safe';

DELETE FROM config
WHERE key LIKE 'midi-binding[%'
  AND json_extract(value, '$.version') IS NOT 5;

DELETE FROM session_config
WHERE key LIKE 'surface[%'
  AND json_extract(value, '$.version') IS NOT 2;
