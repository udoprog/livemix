-- A folder the Library files recordings under, as `project_folders` is for
-- projects. Recordings are stored by identifier, so a folder is nowhere on the
-- disk: `recording_config`'s `folder` key says which folder a recording is in,
-- and this table says which folders there are.
CREATE TABLE library_folders (
    name TEXT PRIMARY KEY
) STRICT;
