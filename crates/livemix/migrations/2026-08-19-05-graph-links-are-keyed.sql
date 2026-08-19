-- A graph link becomes a keyed row on the port it belongs to.
--
-- It had a table of its own — five columns and an index — for something that
-- belongs to exactly one port and is only ever asked for by that port. As
-- `graph-link[0x1f]` in `port_config` it is a row found the way every other
-- thing a port holds is found, and the cascade that took a port's links with it
-- is the one `port_config` already has.
--
-- What the row holds is a whole `api::GraphLinkConfig` as one JSON object, which
-- is what a keyed value being JSON buys: the rule was already a JSON tree in a
-- column of its own, and it stays one rather than being flattened.
--
-- `json_object` builds it here rather than in Rust, so a database that has
-- already been migrated needs no pass over it at startup. The keys are spelled
-- as musli's `name_all = "kebab-case"` spells them, which is the one place this
-- schema and that struct could drift. `json(rules)` rather than `rules` so the
-- tree is embedded as a tree rather than as a string holding one.
--
-- The identifier is rendered as the same lowercase hex `api::ConfigKey` prints,
-- which is what `graph_link_key` produces and `graph_link_of` reads back.

INSERT INTO port_config (port_id, key, value)
SELECT
    port_id,
    'graph-link[0x' || format('%x', id) || ']',
    json_object(
        'channel', channel,
        'direction', CASE direction WHEN 1 THEN 'out' ELSE 'in' END,
        'rule', json(rules),
        -- `json(...)` rather than the comparison itself: SQLite has no boolean,
        -- so `enabled != 0` would land in the object as the number `1` where
        -- `api::GraphLinkConfig` reads a JSON boolean.
        'enabled', json(CASE WHEN enabled != 0 THEN 'true' ELSE 'false' END)
    )
FROM graph_links;

DROP TABLE graph_links;
