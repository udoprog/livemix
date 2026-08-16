-- What a recording's samples are, as opposed to how many of them there are a
-- second. See the `recordings` table in the base schema for what it means; the
-- two have to agree, because a fresh database gets that one and an existing
-- database gets this.
--
-- Defaulted to `0`, which is 32-bit float — the format livemix records in and
-- the only one any existing row can be, so every recording already stored reads
-- back as exactly what it is.
ALTER TABLE recordings ADD COLUMN format INTEGER NOT NULL DEFAULT 0;
