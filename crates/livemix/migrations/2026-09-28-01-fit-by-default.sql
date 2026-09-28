UPDATE track_config
SET value = '1'
WHERE key = 'fold' AND json_extract(value, '$') IS NOT 1;

UPDATE project_track_config
SET value = '1'
WHERE key = 'fold' AND json_extract(value, '$') IS NOT 1;
