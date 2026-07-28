-- Solo safe: a strip that an in-place solo leaves standing.
--
-- Solo used to have one answer to "where do I hear it" — a cue bus, carried on
-- whatever outputs were flagged monitors — so nothing in the mix ever moved and
-- there was nothing for a strip to be exempt from. Now that solo can also work
-- in place, pulling down everything that was not soloed, a reverb return or a
-- talkback needs to say so: auditioning a channel without its return is not what
-- that channel sounds like, and a talkback that went away the moment anything
-- was soloed would go away exactly when it was wanted.
--
-- A column beside `solo` on all four tables that have one, because it is the
-- same set of things: both sides of the graph, every bus, every send, and every
-- DCA. Off by default, which is what every strip did before it could say
-- otherwise.
ALTER TABLE ports ADD COLUMN solo_safe INTEGER NOT NULL DEFAULT 0;
ALTER TABLE buses ADD COLUMN solo_safe INTEGER NOT NULL DEFAULT 0;
ALTER TABLE bus_input_links ADD COLUMN solo_safe INTEGER NOT NULL DEFAULT 0;
ALTER TABLE dcas ADD COLUMN solo_safe INTEGER NOT NULL DEFAULT 0;
