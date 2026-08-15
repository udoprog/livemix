-- A lane carries no mute of its own.
--
-- It plays back *into* a strip, so what silences it is that strip's mute —
-- already built, already the mixer's, and what the button on a lane head now
-- presses. Two mutes over one signal is two answers to one question, and the
-- audio thread was applying both.
ALTER TABLE tracks DROP COLUMN mute;
