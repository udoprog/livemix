-- The bus master fader becomes a control target like any other.
--
-- `buses.gain` has existed since the first migration and has always been applied
-- to every route in the bus; it simply had no way to be set. Making the bus a
-- `ControlTarget` gives it the same mute, solo, control-group assignment and
-- metering every other fader has, which is what these columns are for.
--
-- The defaults are the state a bus has been in all along: unmuted, unsoloed, and
-- metered after the fader.
ALTER TABLE buses ADD COLUMN mute INTEGER NOT NULL DEFAULT 0;
ALTER TABLE buses ADD COLUMN solo INTEGER NOT NULL DEFAULT 0;
ALTER TABLE buses ADD COLUMN meter INTEGER NOT NULL DEFAULT 2;
