-- Where a direct out reads the source strip, as opposed to which of its channels
-- it takes. See `port_output_links` in the base schema for what it means; the two
-- have to agree, because a fresh database gets that one and an existing database
-- gets this.
--
-- Defaulted to `0`, the never-written sentinel, which reads as
-- `api::DIRECT_OUT_INSERTION`: the source as it finally leaves the strip, which
-- is what every row written before this column existed has always done.
ALTER TABLE port_output_links ADD COLUMN insertion INTEGER NOT NULL DEFAULT 0;
