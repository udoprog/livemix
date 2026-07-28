-- Control groups are gone, superseded by DCAs.
--
-- The two did the same job from opposite ends: a control group moved every
-- fader in it to the same place, a DCA leaves each fader where it is and scales
-- what passes it. The second is what a console actually offers, and it is the
-- one that survives a strip being looked at on its own — a fader moved by its
-- group tells you nothing about where it was left.
--
-- The membership goes with them. There is nothing to carry across: a group was
-- a set of strips that moved together, and a DCA is a strip in its own right
-- with its own fader, so there is no rule that turns one into the other without
-- inventing a fader nobody asked for.
DROP TABLE IF EXISTS control_targets;
DROP TABLE IF EXISTS control_groups;
