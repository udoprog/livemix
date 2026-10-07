-- Which declared output of the source plugin a chain key reads. NULL is what
-- leaves the plugin, which every key written before this one reads.
ALTER TABLE port_plugin_chain_keys ADD COLUMN source_output INTEGER;
ALTER TABLE bus_plugin_chain_keys ADD COLUMN source_output INTEGER;
