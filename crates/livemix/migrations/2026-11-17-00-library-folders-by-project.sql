-- Library folders belong to a project's Library, or with `project_id` 0 to the
-- unowned recordings' one. Every folder kept so far is unowned until the
-- one-off assignment at startup gives it to the projects whose recordings are
-- filed in it.
ALTER TABLE library_folders RENAME TO library_folders_unowned;

CREATE TABLE library_folders (
    project_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (project_id, name)
) STRICT;

INSERT INTO library_folders (project_id, name)
SELECT 0, name FROM library_folders_unowned;

DROP TABLE library_folders_unowned;
