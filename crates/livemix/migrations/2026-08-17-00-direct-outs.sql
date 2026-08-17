-- A direct out: one input port delivered straight to an output port, with no
-- bus in between. See the `port_output_links` table in the base schema for what
-- it is and why it carries no fader; the two have to agree, because a fresh
-- database gets that one and an existing database gets this.
CREATE TABLE port_output_links (
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (from_port, to_port)
) STRICT;

CREATE INDEX port_output_links_to ON port_output_links (to_port);
