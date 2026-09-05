-- The schema livemix stores *now*, not what it stored at the start: an empty
-- database is built by this alone and every dated migration is recorded without
-- being run. A schema change is therefore two edits — this file, and a dated
-- migration carrying the same change — which are never both applied to one
-- database. See `db::do_migrations`.

-- Things livemix worked out and would rather not work out again.
--
-- Not settings: nothing here was chosen by anybody, so losing the table costs a
-- restart its history and nothing else. Hence no `json_valid` check and nothing
-- seeded, where `config` has both. `value ANY` because what a row holds depends
-- on its key: the timing history is a `musli::storage` blob. Keys are the closed
-- `ConfigField::CACHE` set, so an unknown one is skipped at load.
CREATE TABLE cache (
    key TEXT PRIMARY KEY,
    value ANY NOT NULL
) STRICT;

-- Settings that belong to the machine rather than to whoever is looking at it.
-- Anything describing a *view* lives in `session_config` instead.
--
-- JSON, like every `*_config` table here: a database livemix wrote is readable
-- by anything that reads JSON, rather than only by something that knows which
-- storage class each key was written with.
CREATE TABLE config (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (json_valid(value))
) STRICT;

-- No opinion about the graph clock, and none about solo: both rows are a version
-- and nothing else, because every field of both envelopes reads back as
-- livemix's own behaviour when it is absent. A seed naming one would be the only
-- row in the database where a value nobody chose is written down as though
-- somebody had.
INSERT INTO config (key, value) VALUES ('graph', '{"version":1}');

INSERT INTO config (key, value) VALUES ('solo', '{"version":1}');

-- A session is a saved way of looking at the mixer. The model is shared by
-- everyone connected; only the view is not, which is why a session owns no audio
-- state at all.
CREATE TABLE sessions (
    id INTEGER PRIMARY KEY
) STRICT;

-- The default session is the one a client joins having chosen nothing, so it
-- always exists and cannot be removed.
INSERT INTO sessions (id) VALUES (0);

-- What a session is, and what it is showing: its name and colours
-- (`ConfigField::SESSION`) beside the settings it keeps to itself, told apart by
-- their key and by nothing else — as a plugin's position is beside its
-- parameters. A key is a `ConfigKey` in its canonical text, so one can name a
-- member rather than only a setting: `window[0x1f]` is one window of `layout`,
-- which is what keeps moving one window from rewriting the arrangement of all of
-- them.
--
-- Only the name is seeded: a session with no `layout` has never been arranged,
-- where one with a `layout` and no `window[…]` rows was arranged into an empty
-- workspace, and the two have to stay tellable apart.
CREATE TABLE session_config (
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (session_id, key)
) STRICT;

INSERT INTO session_config (session_id, key, value)
VALUES (0, 'name', '"default"');

-- A port is an identifier and a side of the graph; everything else it is lives
-- in `port_config`. Keyed costs the same transaction as a column and saves a
-- schema change every time the model grows a field.
--
-- `direction` is the one value with no safe default: a keyed row that failed to
-- load would leave a port an *input* by accident, and an input is on the other
-- side of the machine rather than differently configured.
--
-- `signal` is a column beside it for a related reason and a different one. It
-- decides what format the port negotiates and how much of the graph it occupies,
-- which is not a fact about what the strip *is* — and unlike everything keyed, it
-- cannot be changed after the port exists, so there is no write for it to
-- coalesce. It does have a safe default: `0` is audio, which is what every port
-- written before this column existed was.
CREATE TABLE ports (
    id INTEGER PRIMARY KEY,
    direction INTEGER NOT NULL,
    signal INTEGER NOT NULL DEFAULT 0
) STRICT;

-- A bus is a mix rather than a place in the graph, so it has no side to be on:
-- its row is an identifier and what it carries. See `ports` for why `signal` is
-- a column rather than a keyed setting, and why everything else is keyed.
CREATE TABLE buses (
    id INTEGER PRIMARY KEY,
    signal INTEGER NOT NULL DEFAULT 0
) STRICT;

-- What a port *is*: its position, its width, its name, its colours, and every
-- part of how it is mixed. `api::ConfigField::PORT_ROW` is the closed set of
-- keys.
--
-- JSON, like every `*_config` table here: a gain is `0.5`, a mute is `1`, a name
-- is `"main"`. A key this build has no name for, or a value it cannot read, is
-- skipped at load.
CREATE TABLE port_config (
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (port_id, key)
) STRICT;

-- The same for a bus, minus the two a bus has no answer for: it is a mix rather
-- than a place in the graph, so it has no channel and no direction.
CREATE TABLE bus_config (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (bus_id, key)
) STRICT;

-- A send: the two strips it joins, and nothing else.
--
-- Everything a send *is* — its fader, its mute, its solo, where it is tapped,
-- the map it folds through — is keyed in `bus_input_link_config`
-- (`api::ConfigField::SEND_ROW`). A send is the one link here with a strip's
-- worth of settings on it, because a send *is* a fader, so it gains what the
-- strips gained: a drag settles into one `gain` row.
--
-- The pair stays columned for the reason every foreign key here does: both ends
-- cascade, and that is the whole of what removing a strip does to its routes.
CREATE TABLE bus_input_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    PRIMARY KEY (bus_id, from_port)
) STRICT;

CREATE TABLE bus_input_link_config (
    bus_id INTEGER NOT NULL,
    from_port INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (bus_id, from_port, key),
    FOREIGN KEY (bus_id, from_port)
        REFERENCES bus_input_links (bus_id, from_port) ON DELETE CASCADE
) STRICT;

-- Where a finished mix is delivered. What it carries is one keyed value, the
-- map (`api::ConfigField::BUS_OUTPUT_ROW`): an absent one delivers nothing,
-- which is how the last tick of a route unticks it rather than removing the row.
CREATE TABLE bus_output_links (
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    PRIMARY KEY (bus_id, to_port)
) STRICT;

CREATE TABLE bus_output_link_config (
    bus_id INTEGER NOT NULL,
    to_port INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (bus_id, to_port, key),
    FOREIGN KEY (bus_id, to_port)
        REFERENCES bus_output_links (bus_id, to_port) ON DELETE CASCADE
) STRICT;

-- A **direct out**: one input port delivered straight to an output, with no bus
-- in between — `bus_output_links` with the bus taken out.
--
-- It carries **no fader**; what rides it is the source strip's own, so the level
-- is one that exists on screen. It does carry a tap point, which is why it has
-- one keyed value more than a bus's destination
-- (`api::ConfigField::DIRECT_OUT_ROW`); an absent one is
-- `api::DIRECT_OUT_INSERTION`, the source as it finally leaves the strip.
CREATE TABLE port_output_links (
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    PRIMARY KEY (from_port, to_port)
) STRICT;

CREATE TABLE port_output_link_config (
    from_port INTEGER NOT NULL,
    to_port INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (from_port, to_port, key),
    FOREIGN KEY (from_port, to_port)
        REFERENCES port_output_links (from_port, to_port) ON DELETE CASCADE
) STRICT;

CREATE INDEX port_output_links_to ON port_output_links (to_port);

-- A fader that carries no signal, only the strips assigned to it. No channel
-- layout, because nothing passes through it to have one.
CREATE TABLE dcas (
    id INTEGER PRIMARY KEY
) STRICT;

-- What a DCA *is*: its name, its colours and its fader. Keyed as a port's is.
CREATE TABLE dca_config (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (dca_id, key)
) STRICT;

-- Which strips a DCA rides. `kind` is numbered wider than the two values ever
-- written here because it outlived the `control_targets` table it was shared
-- with and the values are on disk; a bus input (1) is not a DCA target, because
-- a send carries no fader of its own for a DCA to ride.
CREATE TABLE dca_targets (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    port_id INTEGER REFERENCES ports (id) ON DELETE CASCADE,
    bus_id INTEGER REFERENCES buses (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX dca_targets_dca ON dca_targets (dca_id);

-- What one channel of one livemix port is wired to out in the graph is a keyed
-- row on that port: `graph-link[0x1f]` in `port_config`, holding a whole
-- `api::GraphLinkConfig`. It had a table of its own, which was five columns and
-- an index for something that belongs to exactly one port and is only ever
-- asked for by it; the cascade that took a port's links with it is the one
-- `port_config` already has.
--
-- The far end is a *rule* over the properties a PipeWire port and its node
-- publish, not a pair of names: a device that comes back under a different node
-- is the ordinary case. The rule is a tree and stays one, because a keyed value
-- is JSON rather than a scalar.

-- A plugin row is which chain it is in and what it is. Where it stands —
-- `insertion`, `ord`, `enabled`, `output` — is keyed beside it
-- (`api::ConfigField::PLUGIN_ROW`).
--
-- `kind` is the exception for the reason `ports.direction` is, and is read as
-- *text* parsed by the loader: a plugin whose kind this build does not recognize
-- has to be skipped, and a column decoder can only fail the whole query.
CREATE TABLE port_plugins (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    kind TEXT NOT NULL
) STRICT;

CREATE INDEX port_plugins_port ON port_plugins (port_id);

-- What a plugin is set to, and where it stands. The four positional keys share
-- this table with the plugin's *parameters* and cannot collide with them: no
-- descriptor names a bare `insertion`, `ord`, `enabled` or `output`, and
-- `shared::Plugin::set_setting` refuses a key its descriptor does not name.
CREATE TABLE port_plugin_config (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (plugin_id, key)
) STRICT;

CREATE TABLE bus_plugins (
    id INTEGER PRIMARY KEY,
    bus_id INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    kind TEXT NOT NULL
) STRICT;

CREATE INDEX bus_plugins_bus ON bus_plugins (bus_id);

CREATE TABLE bus_plugin_config (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (plugin_id, key)
) STRICT;

-- Where a plugin's detector reads, when it is keyed off another strip.
--
-- A table rather than a column, because a key is a *link* and carries what every
-- link here does: a source, the point it is tapped at, and the map folding one
-- onto the other. Keyed by the input as well as the plugin — every input a
-- plugin declares can be read off a strip, not the detector alone — and one
-- table per host kind, since the two plugin tables have their own identifier
-- spaces and a foreign key has to name one of them.
CREATE TABLE port_plugin_keys (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, input)
) STRICT;

CREATE INDEX port_plugin_keys_source ON port_plugin_keys (source_port);

CREATE TABLE bus_plugin_keys (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    insertion INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, input)
) STRICT;

CREATE INDEX bus_plugin_keys_source ON bus_plugin_keys (source_port);

-- Where one of a plugin's outputs is delivered, beyond the chain it sits in.
--
-- Deliberately not the shape of a key: an input reads one source, where an
-- output is a source like any other and may feed as many destinations as it is
-- pointed at. So the primary key is the output *and* the port — a row per
-- pairing, which is what a matrix of free toggles needs.
--
-- A destination is an output port here and a bus in `port_plugin_bus_taps`. Two
-- tables rather than one with a nullable pair and a discriminant, so that every
-- foreign key stays real and the cascade goes on doing the work.
CREATE TABLE port_plugin_taps (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_port)
) STRICT;

CREATE INDEX port_plugin_taps_to ON port_plugin_taps (to_port);

-- The same, delivering into a bus rather than an output port: an effect on an
-- input channel feeding a bus the way that channel's own send does.
--
-- **Only an input port's chain has this table.** A bus takes its sources while
-- the cycle is mixing buses, which is after the input ports have been read and
-- at or before every other chain there is, so a tap raised anywhere else could
-- not reach a bus in the same cycle. There is deliberately no
-- `bus_plugin_bus_taps`.
CREATE TABLE port_plugin_bus_taps (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_bus INTEGER NOT NULL REFERENCES buses (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_bus)
) STRICT;

CREATE INDEX port_plugin_bus_taps_to ON port_plugin_bus_taps (to_bus);

CREATE TABLE bus_plugin_taps (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    output INTEGER NOT NULL,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, output, to_port)
) STRICT;

CREATE INDEX bus_plugin_taps_to ON bus_plugin_taps (to_port);

-- A recording track: one place to put a take, and one place to hear it back.
--
-- **The two targets and nothing else**; the rest is keyed in `track_config`
-- (`api::ConfigField::TRACK_ROW`). A target stays columned because it is not one
-- value but a discriminant and two foreign keys, and because the cascades here
-- are the whole of what detaching a lane and un-feeding one are made of.
--
-- `kind` 0 is a lane with **no tap at all**, which is a real state: a lane
-- outlives the strip it was recording, because its takes are the one thing here
-- that cannot be made again. `feed_*` is where it plays back when that is not
-- where it taps, and *replaces* the tap rather than adding to it — which is the
-- only way to sum every lane into one aux bus.
--
-- The tap's keys cascade and the feed's are `SET NULL`, and that difference is
-- the point: a lane whose tap goes away is detached and kept, and one whose feed
-- goes away falls back to its tap. Neither is a reason to delete a lane.
CREATE TABLE tracks (
    id INTEGER PRIMARY KEY,
    kind INTEGER NOT NULL DEFAULT 0,
    port_id INTEGER REFERENCES ports (id) ON DELETE CASCADE,
    bus_id INTEGER REFERENCES buses (id) ON DELETE CASCADE,
    feed_kind INTEGER NOT NULL DEFAULT 0,
    feed_port_id INTEGER REFERENCES ports (id) ON DELETE SET NULL,
    feed_bus_id INTEGER REFERENCES buses (id) ON DELETE SET NULL
) STRICT;

CREATE INDEX tracks_port ON tracks (port_id);

CREATE INDEX tracks_bus ON tracks (bus_id);

CREATE INDEX tracks_feed_port ON tracks (feed_port_id);

CREATE INDEX tracks_feed_bus ON tracks (feed_bus_id);

-- What a track *is*: its name, its colours, how tall it stands, where it taps,
-- what it does with a take that does not fit, whether it is armed, and its
-- playback level. `api::ConfigField::TRACK_ROW` is the closed set of keys.
--
-- `mute` and `solo` among them are the **lane's own**, not the tapped strip's:
-- silencing a channel takes what is live on it away with the takes, and soloing
-- a lane is muting the other lanes and stops there.
CREATE TABLE track_config (
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (track_id, key)
) STRICT;

-- One recording: a file on the disk, and what it holds.
--
-- **Separate from the takes that play it**, because one recording may be played
-- by several — a cut leaves two and a copy makes a third, none of which touches
-- a byte of audio. What is true of the *file* is therefore written down once.
--
-- Its row is an **identifier alone**, further than the strips, the lanes and the
-- takes go: it is the one row here holding no foreign key and queried by
-- nothing, so there is nothing a half-load could put in the wrong place. See
-- `api::ConfigField::RECORDING_ROW`.
CREATE TABLE recordings (
    id INTEGER PRIMARY KEY
) STRICT;

-- What a recording *is*. `file` is a name within the tracks directory and never
-- a path, since the directory is a setting. `rate`, `channels` and `format` are
-- what the file holds, kept here so a take can be drawn, placed and refused
-- without opening it — and are *editable*, which matters only for files livemix
-- did not write. `frames` is what bounds a resize; `started` is what the file is
-- named after.
CREATE TABLE recording_config (
    recording_id INTEGER NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (recording_id, key)
) STRICT;

-- One take: a stretch of one recording, placed on one lane.
--
-- **The two rows it names and nothing else**; where it sits, the stretch it
-- plays, where it stands in the stack and whether it is silenced are keyed in
-- `snippet_config`. Those two stay columned because they are foreign keys —
-- a take whose keys failed to read is in the wrong place on the tape, where one
-- whose lane failed to read is a take nothing can find — and because both
-- indexes are on them.
--
-- Editing is non-destructive and these rows are the whole of what an edit
-- writes: **no recorded file is ever rewritten**, which is why the recording is
-- not cascaded from and why a file goes only once `tracks::store::reap` finds
-- nothing naming it.
CREATE TABLE snippets (
    id INTEGER PRIMARY KEY,
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    recording_id INTEGER NOT NULL REFERENCES recordings (id)
) STRICT;

CREATE INDEX snippets_track ON snippets (track_id);
CREATE INDEX snippets_recording ON snippets (recording_id);

-- What a take *is*: where it sits, what stretch it plays, where it stands in the
-- stack and whether it is heard (`api::ConfigField::SNIPPET_ROW`). These are
-- numbers a hand moves, so the flush coalescing them by key is worth having
-- twice over.
CREATE TABLE snippet_config (
    snippet_id INTEGER NOT NULL REFERENCES snippets (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (snippet_id, key)
) STRICT;
