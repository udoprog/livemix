INSERT INTO track_config (track_id, key, value)
SELECT track_id, 'playback-insertion', value FROM track_config WHERE key = 'insertion'
ON CONFLICT(track_id, key) DO UPDATE SET value = excluded.value;
