id: control-surfaces
title: Control surfaces
kind: reference
version: 0.0.0

A **control surface** is an on-screen grid of controls you choose. Put a vocal
fader, a reverb parameter and a transport button together without rearranging
[the mixer](mixer). It needs no hardware or MIDI connection. Physical
controllers and their mappings are covered in [MIDI](midi).

## Build a surface

Open **Surfaces** in the toolbar's windows menu and use the add button. Or
right-click a control where it already lives and add it to a new surface.
The same menu adds a control to an existing surface.

Each cell is a **live reference**, not a copy. Changing its value changes the
original control immediately, and changes made elsewhere appear here too. Removing a
cell does not remove its channel, effect or mapping.

## Arrange, then work

Unlock the surface with its pencil to move, resize or remove cells. Columns
and Rows set the grid's room. Lock it again to work the controls; while it is
unlocked, a press arranges the surface rather than changing the mix.

Right-click a control and choose **Drawn as** to change that cell's widget.
Only suitable choices are offered: a continuous value can be a knob or slider,
while a switch is not offered a fader. This changes the presentation, not what the
control does. An unavailable control stays greyed until it has something to
control.

## Keep or remove it

The settings button names and colors a surface. Its grid belongs to the current
session, while the mixer values it controls remain shared.

Closing the window keeps the surface. Open it again from **Surfaces**. Removing
the surface there asks for confirmation and discards its arrangement, not the
underlying controls.
