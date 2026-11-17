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
--
-- Nothing is seeded into it, and a seed naming a setting would be the only row
-- in the database where a value nobody chose is written down as though somebody
-- had. 'graph' and 'solo' were both written as a bare version and no setting at
-- all, because every field of either envelope reads back as livemix's own
-- behaviour when it is absent -- so each row said exactly what a missing one
-- says, while still carrying a version that could fall behind the build. Solo's
-- did: it moved to 2 without the seed, and every start after that read a row it
-- could not understand and warned about a setting nobody had made. Graph was one
-- bump from the same thing, and nothing warns for graph, so it would have gone
-- dead in silence instead. The first setting somebody actually chooses writes
-- its own row.
CREATE TABLE config (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (json_valid(value))
) STRICT;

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
CREATE TABLE ports (
    id INTEGER PRIMARY KEY,
    direction INTEGER NOT NULL
) STRICT;

-- A bus is a mix rather than a place in the graph, so it has no side to be on:
-- its signal is only the initial display preference, not a transport format.
CREATE TABLE buses (
    id INTEGER PRIMARY KEY,
    signal INTEGER NOT NULL DEFAULT 0
) STRICT;

-- What a port *is*: its position, its width, its name, its colours, and every
-- part of how it is mixed. `api::ConfigField::PORT_ROW` is the closed set of
-- keys.
--
-- JSON, like every `*_config` table here: a gain is `0.5`, a mute is `true`, a name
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

-- What one livemix port is wired to out in the graph is a keyed row on that
-- port: `graph-link[0x1f]` in `port_config`, holding a whole versioned
-- `api::GraphLinkConfig`. It had a table of its own, which was five columns and
-- an index for something that belongs to exactly one port and is only ever
-- asked for by it; the cascade that took a port's links with it is the one
-- `port_config` already has.
--
-- The far end is a *rule* over the properties a PipeWire port and its node
-- publish, not a pair of names: a device that comes back under a different node
-- is the ordinary case. The rule is a tree and stays one, because a keyed value
-- is JSON rather than a scalar. Its `target` says what the rule names: whole
-- devices spread over the strip by a layout (`{"type":"node","layout":...}`),
-- or ports onto one strip channel (`{"type":"port","channel":1}`). A row of
-- another version, or without one, is refused whole.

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

-- Where a plugin's input reads when it is keyed off an earlier plugin in its
-- own chain rather than off a strip.
--
-- Beside the strip keys rather than in them, since a strip key's source is a
-- port and a foreign key to it. The source plugin is named by its identifier
-- and deliberately without a foreign key: the desk drops a key whose source
-- was removed, moved after the plugin listening or lacks the output named, and
-- the loader drops one it finds that way. `source_output` names one of the
-- source's declared outputs; NULL is what leaves the plugin.
CREATE TABLE port_plugin_chain_keys (
    plugin_id INTEGER NOT NULL REFERENCES port_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_plugin INTEGER NOT NULL,
    channels INTEGER NOT NULL DEFAULT 0,
    source_output INTEGER,
    PRIMARY KEY (plugin_id, input)
) STRICT;

CREATE TABLE bus_plugin_chain_keys (
    plugin_id INTEGER NOT NULL REFERENCES bus_plugins (id) ON DELETE CASCADE,
    input INTEGER NOT NULL,
    source_plugin INTEGER NOT NULL,
    channels INTEGER NOT NULL DEFAULT 0,
    source_output INTEGER,
    PRIMARY KEY (plugin_id, input)
) STRICT;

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

-- What a recording *is*. `file` is where it is within the tracks directory,
-- its identifier under a directory named for the identifier's first byte, and
-- never a path, since the directory is a setting. `name` and `folder` are what
-- the Library calls it and files it under; nothing on the disk carries them. `rate`, `channels` and `format` are
-- what the file holds, kept here so a take can be drawn, placed and refused
-- without opening it — and are *editable*, which matters only for files livemix
-- did not write. `frames` is what bounds a resize; `started` is when it was
-- made; `notes-edited` is when a MIDI recording's notes were last edited, and
-- absent where they never have been. `project` is the project that owns it,
-- whose Library lists it, and absent for an unowned recording; removing a
-- project leaves its recordings unowned.
CREATE TABLE recording_config (
    recording_id INTEGER NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (recording_id, key)
) STRICT;

-- What has been done to a recording's file.
CREATE TABLE recording_history (
    id INTEGER PRIMARY KEY,
    recording_id INTEGER NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    action TEXT NOT NULL,
    outcome TEXT NOT NULL,
    detail TEXT
) STRICT;

-- One take: a collection of recording parts, placed on one lane.
--
-- The lane and first recording remain foreign keys. The complete ordered part
-- list is one versioned `parts` value in `snippet_config`; every recording it
-- names is checked on load. A missing or unsupported envelope rejects the take.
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

-- Position, complete parts collection, order and mute
-- (`api::ConfigField::SNIPPET_ROW`). Replacing the single parts value also
-- replaces a shorter collection; omitted indexed rows cannot survive an edit.
CREATE TABLE snippet_config (
    snippet_id INTEGER NOT NULL REFERENCES snippets (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (snippet_id, key)
) STRICT;

-- One deleted take, kept by file name rather than by a foreign key: the
-- `recordings` row for a take that has been set aside is gone by the time this
-- is read (see `tracks::store::reap`'s orphaned-recordings sweep), and the row
-- here outlives the file itself once it is later pruned from disk.
CREATE TABLE retired_takes (
    file TEXT PRIMARY KEY,
    pass TEXT NOT NULL,
    at INTEGER NOT NULL
) STRICT;

CREATE TABLE done (
    name TEXT PRIMARY KEY
) STRICT;

-- A project: a named, saved copy of the whole tracks state.
--
-- Its row is an **identifier alone**, as `recordings` and `sessions` are: what
-- a project is called and when it was saved are keyed in `project_config`
-- (`api::ConfigField::PROJECT_ROW`), and the arrangement itself is the four
-- tables below. There are many projects and no current one -- opening a project
-- copies it onto the live tables and nothing here remembers that it happened.
CREATE TABLE projects (
    id INTEGER PRIMARY KEY
) STRICT;

-- What a project is: its name, and the wall clock it was last saved at.
CREATE TABLE project_config (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (project_id, key)
) STRICT;

-- A saved lane, mirroring `tracks` column for column so that saving and loading
-- are the same values the live tables hold rather than a second encoding that
-- can drift from them.
--
-- **The mirrors name nothing outside the project.** `tracks` cascades from its
-- tap because detaching a strip is what detaching a lane is made of, and that is
-- right for a lane somebody is using; it is wrong for one written down. A saved
-- project is a record of what the desk looked like, and a port disappearing is
-- not an edit to it. So `port_id`, `bus_id` and the feed keys are plain
-- integers here: they are resolved when the project is opened, against whatever
-- the desk holds then, and a target that has gone away opens as no target at
-- all -- which is `kind` 0, a real lane with no tap, exactly as it is live.
--
-- `id` is the lane's own identifier as it was saved, kept so that the takes
-- below can name their lane. It is not unique across projects and is not a
-- `tracks` id: opening a project mints new ones.
CREATE TABLE project_tracks (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    id INTEGER NOT NULL,
    kind INTEGER NOT NULL DEFAULT 0,
    port_id INTEGER,
    bus_id INTEGER,
    feed_kind INTEGER NOT NULL DEFAULT 0,
    feed_port_id INTEGER,
    feed_bus_id INTEGER,
    PRIMARY KEY (project_id, id)
) STRICT;

-- A saved lane's settings, keyed exactly as `track_config` is.
CREATE TABLE project_track_config (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (project_id, track_id, key)
) STRICT;

-- A saved take, mirroring `snippets`.
--
-- `recording_id` is **not** a foreign key, and that is the whole of what keeps a
-- saved project playable. A recording is kept alive while anything names it, and
-- `Tracks::recording_references` counts saved projects among the things that do
-- -- so the row a take here names is normally still there. Were this a cascade
-- anyway, the one case it fired in is the case where it does the most damage:
-- a recording removed from the library takes the take out of every project that
-- ever used it, silently, and restoring the recording does not bring it back.
-- Held as a plain id instead, the take survives, and opening the project finds
-- the recording again the moment it is restored.
CREATE TABLE project_snippets (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    id INTEGER NOT NULL,
    track_id INTEGER NOT NULL,
    recording_id INTEGER NOT NULL,
    PRIMARY KEY (project_id, id)
) STRICT;

CREATE INDEX project_snippets_track ON project_snippets (project_id, track_id);

-- A saved take's settings, keyed exactly as `snippet_config` is -- the complete
-- versioned `parts` envelope among them, which is where every recording a take
-- really plays is named.
CREATE TABLE project_snippet_config (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    snippet_id INTEGER NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (project_id, snippet_id, key)
) STRICT;

-- A folder projects are filed under.
--
-- A folder is a name and nothing else, so its name is its row. It is kept here
-- rather than read back off the projects filed in it because a folder made to
-- file something into later holds nothing yet, and a folder whose last project
-- was filed elsewhere still holds nothing -- both would be gone the moment the
-- window that made them closed. `project_config`'s `folder` key still says
-- which folder a project is in; this table says which folders there are.
CREATE TABLE project_folders (
    name TEXT PRIMARY KEY
) STRICT;

-- A folder the Library files recordings under, as `project_folders` is for
-- projects. Recordings are stored by identifier, so a folder is nowhere on the
-- disk: `recording_config`'s `folder` key says which folder a recording is in,
-- and this table says which folders there are.
--
-- Each project's Library has folders of its own: `project_id` is the project
-- that owns them, as `recording_config`'s `project` key is for a recording, and
-- 0 is the unowned recordings' Library. Not a foreign key: a removed project's
-- folders go to the unowned Library with its recordings.
CREATE TABLE library_folders (
    project_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (project_id, name)
) STRICT;
