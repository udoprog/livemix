DELETE FROM config
WHERE key = 'graph'
  AND json_type(value) = 'object'
  AND NOT EXISTS (
      SELECT 1
      FROM json_each(config.value) AS field
      WHERE field.key <> 'version'
  );
