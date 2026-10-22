-- A graph link says whether it is exclusive: whether livemix takes every other
-- link off the ports its rule matches. Version 1 rows had no such field and are
-- refused whole by a build that writes version 2, so each is carried forward
-- as not exclusive, which is what it did.

UPDATE port_config
SET value = json_set(value, '$.version', 2, '$.exclusive', json('false'))
WHERE key LIKE 'graph-link[%'
    AND json_extract(value, '$.version') = 1;
