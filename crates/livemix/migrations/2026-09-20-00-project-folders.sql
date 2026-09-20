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

-- Every folder a project is already filed in is a folder that exists.
INSERT OR IGNORE INTO project_folders (name)
SELECT json_extract(value, '$') FROM project_config
WHERE key = 'folder' AND json_extract(value, '$') <> '';
