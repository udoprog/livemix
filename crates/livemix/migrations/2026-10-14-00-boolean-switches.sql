-- Switches were written as the numbers 0 and 1. They are JSON booleans now, and
-- a number no longer reads as a switch, so every numeric row under a switch key
-- is rewritten to the boolean it meant: zero is off, anything else is on.

UPDATE config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key IN ('midi-log', 'virtual')
    AND json_type(value) IN ('integer', 'real');

UPDATE port_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key IN (
        'desktop', 'device', 'midi-enabled', 'controller-managed', 'virtual',
        'auto-output-delay', 'report-latency', 'mute', 'solo', 'analyze', 'monitor'
    )
    AND json_type(value) IN ('integer', 'real');

UPDATE bus_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key IN ('desktop', 'midi-enabled', 'mute', 'solo', 'analyze')
    AND json_type(value) IN ('integer', 'real');

UPDATE dca_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key IN ('desktop', 'mute', 'solo')
    AND json_type(value) IN ('integer', 'real');

UPDATE bus_input_link_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key IN ('enabled', 'mute', 'solo', 'analyze')
    AND json_type(value) IN ('integer', 'real');

UPDATE track_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key IN ('armed', 'mute', 'solo')
    AND json_type(value) IN ('integer', 'real');

UPDATE project_track_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key IN ('armed', 'mute', 'solo')
    AND json_type(value) IN ('integer', 'real');

UPDATE snippet_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key = 'mute'
    AND json_type(value) IN ('integer', 'real');

UPDATE project_snippet_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key = 'mute'
    AND json_type(value) IN ('integer', 'real');

UPDATE recording_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE key = 'removed'
    AND json_type(value) IN ('integer', 'real');

UPDATE port_plugin_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE (
        key IN ('enabled', 'stereo-link', 'gate', 'listen', 'highpass.enabled', 'lowpass.enabled')
        OR key LIKE 'band[%].enabled'
    )
    AND json_type(value) IN ('integer', 'real');

UPDATE bus_plugin_config
SET value = CASE WHEN json_extract(value, '$') != 0 THEN 'true' ELSE 'false' END
WHERE (
        key IN ('enabled', 'stereo-link', 'gate', 'listen', 'highpass.enabled', 'lowpass.enabled')
        OR key LIKE 'band[%].enabled'
    )
    AND json_type(value) IN ('integer', 'real');
