-- A graph link names what it connects to with a rule rather than with one exact
-- `node.name` and one exact `port.name`.
--
-- The pair could only ever name a device that comes back exactly as it went: an
-- interface that is unplugged and plugged back in is a new node, and an
-- application that puts a stream index in its node name is a different name
-- every run. A rule is a boolean expression over every property the port and its
-- node publish, so the same link can say "any capture channel of the Scarlett"
-- and go on meaning it.
--
-- Every existing link is exactly the rule its two names spelled out, so it
-- converts without asking anyone anything, and goes on connecting what it
-- connected before. `json_object` builds it rather than string concatenation:
-- the values are user data, and quoting them by hand here is one apostrophe away
-- from a row that no longer parses.
--
-- The default is `{"type":"any"}`, which is the rule that matches *nothing*.
-- It is only ever seen by a row the UPDATE below did not reach, and a link that
-- silently connects nothing is a far better failure than one that connects
-- everything.
ALTER TABLE graph_links ADD COLUMN rules TEXT NOT NULL DEFAULT '{"type":"any"}';

UPDATE graph_links
SET rules = json_object(
    'type', 'all',
    'rules', json_array(
        json_object('type', 'eq', 'property', 'node.name', 'value', node_name),
        json_object('type', 'eq', 'property', 'port.name', 'value', port_name)
    )
);

-- `object.path` goes with them. It was carried for diagnostics beside the two
-- names that did the matching; a rule can name it like any other property, and
-- a copy kept beside the rule would be a second answer to what this link is
-- looking for.
ALTER TABLE graph_links DROP COLUMN node_name;

ALTER TABLE graph_links DROP COLUMN port_name;

ALTER TABLE graph_links DROP COLUMN object_path;
