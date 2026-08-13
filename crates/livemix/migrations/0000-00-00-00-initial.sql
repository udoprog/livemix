-- Things livemix worked out and would rather not work out again.
--
-- Not settings: nothing in here is chosen by anybody, and losing the whole table
-- costs a restart its history and nothing else. That is the difference from
-- `config`, and it is why this one has no `json_valid` check and no defaults
-- seeded below: a cache with a row missing is a cache, where a config with a
-- row missing is a mixer that has forgotten something.
--
-- `value ANY`, so what a row holds depends on its key and on nothing else: the
-- timing history is a `musli::storage` blob, and a key added later says what it
-- is beside `ConfigField::CACHE`. The keys are the same closed `ConfigField` set
-- every other keyed table here uses, so a row this build has no name for is
-- skipped at load rather than carried around as something nothing can read.
CREATE TABLE cache (
    key TEXT PRIMARY KEY,
    value ANY NOT NULL
) STRICT;

-- Settings that belong to the machine rather than to whoever is looking at it.
-- Anything that describes a *view* lives in `session_config` instead.
CREATE TABLE config (
    key TEXT PRIMARY KEY,
    payload TEXT NOT NULL CHECK (json_valid(payload))
) STRICT;

-- No opinion about the graph clock: livemix takes whatever quantum the graph
-- negotiates until someone asks for a specific one. A solo is likewise heard as
-- the strip leaves it, matching every other insertion default in livemix.
--
-- Both rows are a version and nothing else, which is what "no opinion" already
-- spells: every field of both envelopes reads back as livemix's own behaviour
-- when it is absent, so a seed naming one would be saying twice what the code
-- says once, and would be the only row in the database where a value nobody
-- chose is written down as though somebody had. It is the same rule the
-- encoders follow, which is why what is seeded and what is written back after
-- an edit are the same shape rather than one shape here and another there.
INSERT INTO config (key, payload) VALUES ('graph', '{"version":1}');

INSERT INTO config (key, payload) VALUES ('solo', '{"version":1}');

-- A session is a saved way of looking at the mixer: which windows are open,
-- which groups of strips are on show, how many at a time. The model itself is
-- shared by everyone connected; only the view is not, which is why a session
-- owns no audio state at all.
CREATE TABLE sessions (
    id INTEGER PRIMARY KEY
) STRICT;

-- The default session is the one a client joins when it has chosen nothing, so
-- it always exists and cannot be removed. Seeded here rather than created by
-- the first client to ask for it.
INSERT INTO sessions (id) VALUES (0);

-- What a session *is*, as opposed to what it is showing: its name and the
-- colours it is drawn in. Keyed exactly as a port's or a bus's configuration is,
-- so a setting can be added without a schema change.
CREATE TABLE sessions_config (
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (session_id, key)
) STRICT;

INSERT INTO sessions_config (session_id, key, value)
VALUES (0, 'name', 'default');

-- The application-level JSON settings a session keeps to itself: the same shape
-- as `config`, one set per session.
--
-- The key is a `ConfigKey` in its canonical text, which is what lets one of
-- these name a member rather than only a setting: `layout` is the workspace, and
-- `window[0x1f]` is one window of it. A row per window is what keeps moving one
-- window from rewriting the arrangement of all of them.
--
-- Nothing is seeded here. A session with no `layout` row has never been
-- arranged, and comes up showing what livemix ships; a session with one and no
-- `window[…]` rows was arranged into an empty workspace, which is a different
-- thing and has to stay tellable from it.
CREATE TABLE session_config (
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    PRIMARY KEY (session_id, key)
) STRICT;

CREATE TABLE ports (
    id INTEGER PRIMARY KEY,
    direction INTEGER NOT NULL,
    ord INTEGER NOT NULL DEFAULT 0,
    trim REAL NOT NULL DEFAULT 1.0,
    -- Which of this port's channels are inverted, one bit per channel. Beside
    -- the trim because it is applied where the trim is, at the head of the
    -- strip. Only an input port has one.
    polarity INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    -- Whether an in-place solo leaves this strip standing, and whether it is in
    -- the cue whenever anything is soloed. A column on every table that has a
    -- `solo`, because it is the same set of strips.
    solo_safe INTEGER NOT NULL DEFAULT 0,
    balance REAL NOT NULL DEFAULT 0.0,
    analyze INTEGER NOT NULL DEFAULT 0,
    meter INTEGER NOT NULL DEFAULT 0,
    kind INTEGER NOT NULL DEFAULT 0,
    -- Whether this port is somewhere the solo cue is heard. Only meaningful on
    -- an output port: a monitor is somewhere a signal leaves for.
    monitor INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE buses (
    id INTEGER PRIMARY KEY,
    ord INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    balance REAL NOT NULL DEFAULT 0.0,
    analyze INTEGER NOT NULL DEFAULT 0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    solo_safe INTEGER NOT NULL DEFAULT 0,
    meter INTEGER NOT NULL DEFAULT 0,
    kind INTEGER NOT NULL DEFAULT 0
) STRICT;

-- What a port *is*, as opposed to how it is mixed: its name, the position it
-- carries, and the colours it is drawn in. Keyed rather than columned so a
-- setting can be added without a schema change, exactly as a plugin's are.
CREATE TABLE ports_config (
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (port_id, key)
) STRICT;

-- The same for a bus. A bus is a mix rather than a place in the graph, so it
-- has a name and colours but no channel.
CREATE TABLE buses_config (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (bus_id, key)
) STRICT;

CREATE TABLE bus_input_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    enabled INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    solo_safe INTEGER NOT NULL DEFAULT 0,
    balance REAL NOT NULL DEFAULT 0.0,
    analyze INTEGER NOT NULL DEFAULT 0,
    meter INTEGER NOT NULL DEFAULT 0,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (bus_id, from_port)
) STRICT;

CREATE TABLE bus_output_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (bus_id, to_port)
) STRICT;

-- A fader that carries no signal, only the strips assigned to it. Its gain
-- multiplies theirs and its mute, solo and solo safe are theirs; it has no
-- channel layout because there is nothing passing through it to have one.
CREATE TABLE dcas (
    id INTEGER PRIMARY KEY,
    ord INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    solo_safe INTEGER NOT NULL DEFAULT 0
) STRICT;

-- What a DCA *is*: its name and colours. Keyed exactly as a port's or a bus's
-- configuration is.
CREATE TABLE dcas_config (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (dca_id, key)
) STRICT;

-- Which strips a DCA rides. `kind` is numbered wider than the two values ever
-- written here, because it outlived the `control_targets` table it was shared
-- with and the values are on disk; a bus input (1) is not a DCA target, because
-- a send carries no fader of its own for a DCA to ride.
CREATE TABLE dca_targets (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    port_id INTEGER REFERENCES ports (id) ON DELETE CASCADE,
    bus_id INTEGER REFERENCES buses (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX dca_targets_dca ON dca_targets (dca_id);

-- What one channel of one livemix port is wired to in the wider PipeWire graph.
--
-- The far end is a *rule* over the properties a PipeWire port and its owning
-- node publish, not a pair of names: a device that comes back under a different
-- node, or numbers its ports differently between sessions, is the ordinary case
-- rather than the exception, and an exact pair could not name it at all.
--
-- Stored as the JSON tree the rule is (`api::Rule`), rather than as the language
-- it is written in: the tree is what a rule *is*, and a column holding one
-- should be readable by anything that opens this database rather than only by
-- something carrying the parser. Plural because one link's rule is usually a
-- conjunction of several (`node.name = "x" and port.name = "y"`), even though
-- it is one tree.
CREATE TABLE graph_links (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    direction INTEGER NOT NULL,
    rules TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    channel INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX graph_links_port ON graph_links (port_id);

-- `output` is which of the plugin's outputs carries on down the chain, as its
-- descriptor indexes them. `0` is the main output, which is both the default and
-- the "never written" sentinel, and they mean the same thing here.
CREATE TABLE port_plugins (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    insertion INTEGER NOT NULL DEFAULT 0,
    ord INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    output INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX port_plugins_port ON port_plugins (port_id);

CREATE TABLE port_plugin_settings (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (plugin_id, key)
) STRICT;

CREATE TABLE bus_plugins (
    id INTEGER PRIMARY KEY,
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    insertion INTEGER NOT NULL DEFAULT 0,
    ord INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    output INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX bus_plugins_bus ON bus_plugins (bus_id);

CREATE TABLE bus_plugin_settings (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value ANY NOT NULL,
    PRIMARY KEY (plugin_id, key)
) STRICT;

-- Where a plugin's detector reads, when it is keyed off another strip.
--
-- A table rather than a column on the plugin, because a sidechain is a *link*
-- and carries what every other link here carries: a source, the point on that
-- source it is tapped at, and the channel map folding one onto the other. It is
-- shaped like `bus_input_links` for exactly that reason, and read the same way.
--
-- One row per plugin: a plugin has a single detector, so a link either exists or
-- it does not, and breaking it is deleting the row rather than writing a
-- sentinel into it. A row per host kind, matching the settings tables: the two
-- plugin tables have their own identifier spaces, so a foreign key has to name
-- one of them.
CREATE TABLE port_plugin_sidechains (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id)
) STRICT;

CREATE INDEX port_plugin_sidechains_source ON port_plugin_sidechains (source_port);

CREATE TABLE bus_plugin_sidechains (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id)
) STRICT;

CREATE INDEX bus_plugin_sidechains_source ON bus_plugin_sidechains (source_port);

-- Where one of a plugin's outputs is delivered, beyond the chain it sits in.
--
-- The other half of `*_plugin_sidechains`, and deliberately not the same shape.
-- A detector has one input, so a key is one row per plugin and making a second
-- breaks the first. An output is a source like any other here, so it may feed as
-- many destinations as it is pointed at: the key is the output *and* the port,
-- and a row per pairing is what a routing matrix of free toggles needs.
--
-- A destination is always an output port. Both ends cascade, so a port that goes
-- away takes the taps aimed at it with it, exactly as `bus_output_links` does.
CREATE TABLE port_plugin_taps (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_port)
) STRICT;

CREATE INDEX port_plugin_taps_to ON port_plugin_taps (to_port);

CREATE TABLE bus_plugin_taps (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_port)
) STRICT;

CREATE INDEX bus_plugin_taps_to ON bus_plugin_taps (to_port);
