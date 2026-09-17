DELETE FROM config
WHERE key = 'solo'
  AND json_extract(value, '$.version') IS NOT 2;
