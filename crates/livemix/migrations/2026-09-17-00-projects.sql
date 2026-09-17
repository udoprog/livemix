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
