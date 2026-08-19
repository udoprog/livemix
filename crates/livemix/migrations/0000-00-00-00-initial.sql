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
--
-- JSON, like every `*_config` table here: a database livemix wrote can be read
-- by anything that reads JSON, rather than only by something that knows which
-- storage class each key was written with.
CREATE TABLE config (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (json_valid(value))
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
INSERT INTO config (key, value) VALUES ('graph', '{"version":1}');

INSERT INTO config (key, value) VALUES ('solo', '{"version":1}');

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

-- What a session is, and what it is showing: its name and colours
-- (`ConfigField::SESSION`) beside the application-level settings it keeps to
-- itself, told apart by their key and by nothing else — the same arrangement
-- that lets a plugin's position share a table with its parameters.
--
-- A key is a `ConfigKey` in its canonical text, so one can name a member rather
-- than only a setting: `layout` is the workspace and `window[0x1f]` is one
-- window of it, which is what keeps moving one window from rewriting the
-- arrangement of all of them.
--
-- Only the name is seeded. A session with no `layout` row has never been
-- arranged and comes up showing what livemix ships; one with a `layout` and no
-- `window[…]` rows was arranged into an empty workspace, and the two have to
-- stay tellable apart.
CREATE TABLE session_config (
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (session_id, key)
) STRICT;

INSERT INTO session_config (session_id, key, value)
VALUES (0, 'name', '"default"');

-- A port is an identifier and a side of the graph, and nothing else.
--
-- **Everything else it is lives in `port_config`.** That is what the keyed
-- table was always for — "so a setting can be added without a schema change" —
-- and what made it worth actually doing is the flush: persistence coalesces by
-- key and writes on a clock, so a column and a keyed row cost the same
-- transaction, while a column costs a schema change and a widening `UpsertPort`
-- statement every time the model grows a field. Keyed, a fader drag settles into
-- one `gain` row rather than restating the whole strip.
--
-- `direction` is the exception, and it is the only one that could be: it is the
-- one value with no safe default. A keyed row that failed to load would leave a
-- port an *input* by accident, and an input is not a differently-configured
-- output — it is on the other side of the machine, wired to different things and
-- drawn in a different column.
CREATE TABLE ports (
    id INTEGER PRIMARY KEY,
    direction INTEGER NOT NULL
) STRICT;

-- A bus is a mix rather than a place in the graph, so it has no side to be on:
-- its row is an identifier. See `ports` for why everything else is keyed.
CREATE TABLE buses (
    id INTEGER PRIMARY KEY
) STRICT;

-- What a port *is*: its position, its width, its name, the colours it is drawn
-- in, and every part of how it is mixed. See `api::ConfigField::PORT_ROW` for
-- the closed set of keys, and the `ports` table above for why they are here.
--
-- **JSON, like every `*_config` table here.** A gain is `0.5`, a mute is `1`
-- and a name is `"main"` — each its own JSON, so what a row holds depends on
-- its key and on nothing else while still being readable by anything that
-- reads JSON. A key this build has no name for, or a value it cannot read, is
-- skipped at load rather than carried around as something nothing can use.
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

-- A **direct out**: one input port delivered straight to an output port, with
-- no bus in between.
--
-- A bus is a *mix*, and a mix is the wrong shape for a channel that is only
-- going one place: it costs a bus, a name, a fader nobody rides and two links to
-- say what one link says. A desk has had a direct out per channel since long
-- before it had a matrix, and this is that.
--
-- **It carries no fader**, which is why it is `bus_output_links` with the bus
-- taken out rather than `bus_input_links` with the bus taken out. What rides it
-- is the source strip's own fader, so the strip on the surface is the one that
-- moves it; the alternative is a level that exists nowhere on screen.
--
-- It does carry a **tap point**, which it did not while there was nowhere to set
-- one: a route reading somewhere earlier than the end of the strip is the
-- ordinary pre-fader send every desk has, and the surface offers it now.
-- `0` is the never-written sentinel and reads as `api::DIRECT_OUT_INSERTION` —
-- the source as it finally leaves the strip, which is what routing a channel
-- somewhere ordinarily means and what every row written before this column
-- existed has always done.
--
-- So: a row per pairing, both ends cascading, and a `channels` map that assigns
-- nothing delivering nothing, which is how the last tick of a route unticks it.
CREATE TABLE port_output_links (
    from_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    to_port INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    channels INTEGER NOT NULL DEFAULT 0,
    insertion INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (from_port, to_port)
) STRICT;

CREATE INDEX port_output_links_to ON port_output_links (to_port);

-- A fader that carries no signal, only the strips assigned to it. Its gain
-- multiplies theirs and its mute, solo and solo safe are theirs; it has no
-- channel layout because there is nothing passing through it to have one.
CREATE TABLE dcas (
    id INTEGER PRIMARY KEY
) STRICT;

-- What a DCA *is*: its name, its colours and its fader. Keyed exactly as a
-- port's or a bus's configuration is, and for the reason `ports` gives.
CREATE TABLE dca_config (
    dca_id INTEGER NOT NULL REFERENCES dcas (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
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

-- **A plugin row is which chain it is in and what it is.** Where it stands in
-- that chain — `insertion`, `ord`, `enabled`, and which `output` carries on down
-- it — is keyed in the settings table beside it, exactly as a strip's is in
-- `port_config`; `api::ConfigField::PLUGIN_ROW` is that closed set.
--
-- `kind` is the exception for the reason `ports.direction` is: it is the one
-- value with no safe default, since it decides which plugin is instantiated at
-- all. It is also read as *text* and parsed by the loader rather than by a
-- column decoder, because a plugin whose kind this build does not recognize has
-- to be skipped and a decoder can only fail the whole query.
--
-- The four share one table with the plugin's *parameters* and do not collide
-- with them: no descriptor names a bare `insertion`, `ord`, `enabled` or
-- `output` (the equalizer has `output.gain`, which is a different key), and
-- `shared::Plugin::set_setting` refuses any key its descriptor does not name —
-- so a `SetPluginSetting` naming one of these is already refused, and the
-- structure has exactly one door into it.
CREATE TABLE port_plugins (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL REFERENCES ports (id) ON DELETE CASCADE,
    kind TEXT NOT NULL
) STRICT;

CREATE INDEX port_plugins_port ON port_plugins (port_id);

-- What a plugin is set to, and where it stands; see `port_plugins` above.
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

-- A recording track: one place to put a take, and one place to hear it back.
--
-- A track names a strip and a point on it, and that one pair answers both
-- questions rather than two settings that could disagree: it captures what
-- arrives at that point, and it plays back by being summed in at the same point,
-- so a take is heard through exactly what it was recorded through and nothing
-- more. Recording it a second time is not possible, because the capture reads
-- ahead of the injection; see `mixer::capture`.
--
-- `kind` with two nullable foreign keys, exactly as `dca_targets` names a strip,
-- and numbered the same way for the same reason: a send (1) is not a track
-- target, because a send is a route rather than a strip and the four points it
-- could be tapped at are the source port's, which is already nameable here.
--
-- **`kind` 0 is a lane with no tap at all**, which is the ordinary sentinel used
-- everywhere else here and is a real state rather than a missing one: a lane
-- outlives the strip it was recording, because the takes on it are the one thing
-- in this schema that cannot be made again. A port unplugged detaches its lanes
-- instead of taking them with it, and a detached lane records nothing and plays
-- nothing until it is pointed at something.
--
-- The two foreign keys still cascade, but only as a backstop: a strip is never
-- removed with a lane still naming it, because the detach is written in the same
-- batch and every removal is held to the end of one (see `db::Key`).
--
-- **`armed` is the whole answer.** A strip's record button is a proxy for the
-- lanes tapping it — pressing it arms them, and it is lit while any of them is
-- armed — so it is derived from this and has no column of its own. It had one,
-- and the two could be made to disagree: a row saying a channel was armed with
-- no armed lane under it, which silently recorded nothing.
-- **`feed_*` is where the lane plays back, when that is not where it taps.**
-- Unset (`feed_kind` 0) means it plays into its own tap, which is what makes a
-- take heard through exactly what it was recorded through and is what every lane
-- does until it is told otherwise. Set, it *replaces* the tap as a destination
-- rather than adding to it, so there is one answer to where a lane is heard.
--
-- It exists for the one thing a tap cannot express: summing every lane into one
-- aux bus. Without it the only place a take can be heard is the channel it came
-- off, so a rough monitor mix of ten lanes is ten faders to ride.
--
-- These two keys are `SET NULL` rather than `CASCADE`, unlike the tap's above,
-- and the difference is the point: a lane whose *tap* goes away is detached and
-- kept, and a lane whose *feed* goes away simply falls back to its tap. Neither
-- is a reason to delete a lane, and a cascade here would be exactly that. A null
-- key with a `feed_kind` that names a table reads as no feed, which is the same
-- forgiveness the loader applies to every other orphaned reference.
--
-- **What is left here is the two targets and nothing else.** Everything else a
-- lane carries — its order, where on the strip it taps, the channels it folds,
-- where its feed taps, what it does with a take that does not fit, whether it is
-- armed and its playback trim — is a keyed row in `track_config`, exactly as a
-- strip's is in `port_config`. See the `ports` table for the argument, and
-- `api::ConfigField::TRACK_ROW` for the closed set of keys.
--
-- A **target** stays columned because it is not one value: it is a discriminant
-- and two foreign keys, and the cascades above are the whole of what detaching a
-- lane and un-feeding one are made of. Split across a column and a keyed row it
-- could half-load — a `port_id` the loader still holds with a `kind` that failed
-- to read, which is a lane recording from somewhere nothing says. `feed_kind` is
-- likewise with its keys, while `feed_insertion` is keyed like every other point
-- on a strip: an insertion has a safe default and a foreign key does not.
--
-- **`fold` is what a take that does not fit does.** A recording has the width of
-- whatever was tapped when it was made, and where a lane feeds has a width of
-- its own; the two are the same until something is repointed or a take is copied
-- across. `0` refuses, which is the sentinel and the safe answer: reading a
-- stereo file into a mono lane does not mix it down, it interleaves into the
-- wrong stride and comes out garbled at half speed.
--
-- **Muting and soloing are keyed rows, like a strip's** (`ConfigField::Mute`,
-- `ConfigField::Solo` in `TRACK_ROW`). They are the *lane's* own and not the
-- tapped strip's: silencing a channel takes what is live on it away with the
-- takes, where silencing a lane is about which of the takes are being listened
-- to. Soloing a lane is muting the other lanes and stops there — it never
-- reaches the desk's own solo, which carries dim, cue and solo safe with it.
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

-- What a track *is*: its name, the colours it is drawn in, how tall it stands,
-- and everything above that is not one of its two targets. Keyed exactly as a
-- port's, a bus's and a DCA's configuration is, and for the reason `ports`
-- gives. `api::ConfigField::TRACK_ROW` is the closed set of keys.
CREATE TABLE track_config (
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (track_id, key)
) STRICT;

-- One recording: a file on the disk, and what it holds.
--
-- **Separate from the takes that play it**, because one recording may be played
-- by several. A cut leaves two takes over one recording, and copying a take
-- makes a third — none of which touches a byte of audio. Kept as its own row so
-- that what is true of the *file* is written down once: two takes cannot come to
-- disagree about how long it is or how many channels it has, and a take can be
-- resized because there is finally something that says how far there is to go.
--
-- `file` is a name within the tracks directory and never an absolute path: the
-- directory is a setting, and a path stored whole would survive a change to it
-- as a row pointing at nothing.
--
-- `rate`, `channels` and `format` are what the file holds, kept here so a take
-- can be drawn, placed and refused without opening it. A rate that is not the
-- graph's is refused rather than resampled: a take silently played at the wrong
-- speed is worse than one that says it cannot be played.
--
-- All three are *editable*, which matters only for files livemix did not write.
-- Everything it records is 32-bit float at the graph's rate, and `format` `0` is
-- both that and the never-written sentinel; an imported take is whatever the
-- machine that made it produced, and a header that lies leaves a recording that
-- will not play with nothing to do about it. See `api::SampleFormat`.
--
-- `frames` is how long the recording is. **What bounds a resize**: a take may be
-- pulled out to the whole of its recording and no further, and without this the
-- only way to ask would be to open the file.
--
-- `started` is the instant the recording began, in milliseconds since the epoch.
-- It is what the file is named after, kept here so that the name is derivable
-- rather than the only record of when a take was made.
--
-- **All of it is keyed, and this row is an identifier alone** — further than
-- the strips, the lanes and the takes go, because a recording is the one of
-- them with nothing a half-load could put in the wrong place: it holds no
-- foreign key, nothing is queried by anything here, and what a take references
-- is this identifier. A key that fails to read leaves a recording that cannot
-- be played, which the load already had a word for; see
-- `api::ConfigField::RECORDING_ROW`.
CREATE TABLE recordings (
    id INTEGER PRIMARY KEY
) STRICT;

-- What a recording *is*: the file it names, what that file holds, how long it
-- is and when it began. Keyed exactly as a take's configuration is, and for the
-- reason `ports` gives.
CREATE TABLE recording_config (
    recording_id INTEGER NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (recording_id, key)
) STRICT;

-- One take: a stretch of one recording, placed on one lane.
--
-- Editing is deliberately non-destructive and this row is the whole of what an
-- edit writes: moving a take writes `at`, cutting one leaves two rows over the
-- same recording with different `offset` and `len`, resizing one writes those
-- two, copying one writes a new row naming the same recording, and removing one
-- deletes the row. **No recorded file is ever rewritten.** That is what makes an
-- edit cost nothing and a crash cost nothing, and it is why a file is only
-- removed once no take names its recording any more.
--
-- The recording is *not* cascaded from: a take going away must not take the
-- audio with it, because another take may be playing the same recording — which
-- after a cut is the ordinary case. What removes a file is `tracks::store::reap`,
-- asking whether anything still names it.
-- **What is left here is the two rows a take names and nothing else.**
-- Everything a take *is* — where it sits on the transport, the stretch of the
-- recording it plays, where it stands in the lane's stack, whether it is
-- silenced — is a keyed row in `snippet_config`, exactly as a strip's is in
-- `port_config` and a lane's in `track_config`. See the `ports` table for the
-- argument, and `api::ConfigField::SNIPPET_ROW` for the closed set of keys.
--
-- The two references stay columned because they are foreign keys and this is
-- where the cascades live: a take whose keyed rows failed to read is a take at
-- the wrong place on the tape, where one whose lane failed to read is a take
-- nothing can find and one whose recording failed to read is a take pointed at
-- no audio. Both indexes are on those columns, which is the other half of why
-- they are columns — nothing is ever queried by where a take sits.
CREATE TABLE snippets (
    id INTEGER PRIMARY KEY,
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    recording_id INTEGER NOT NULL REFERENCES recordings (id)
) STRICT;

CREATE INDEX snippets_track ON snippets (track_id);
CREATE INDEX snippets_recording ON snippets (recording_id);

-- What a take *is*: where it sits, what stretch it plays, where it stands in
-- the stack and whether it is heard. Keyed exactly as a lane's configuration
-- is, and for the reason `ports` gives. `api::ConfigField::SNIPPET_ROW` is the
-- closed set of keys.
--
-- These are numbers a hand moves — a drag writes `at`, a resize writes `offset`
-- and `len` — so the flush coalescing them by key is worth having twice over.
CREATE TABLE snippet_config (
    snippet_id INTEGER NOT NULL REFERENCES snippets (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (snippet_id, key)
) STRICT;
