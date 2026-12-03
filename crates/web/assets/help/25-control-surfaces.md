id: control-surfaces
title: Control surfaces
kind: reference
version: 0.0.0

A control surface is an **on-screen grid** of selected controls. Combine a vocal
fader, reverb parameter and transport button without rearranging
[the mixer](mixer). For hardware controllers, see [MIDI](midi).

## Create and add controls

1. Open **Surface** in the windows menu and use **+** to create a surface.
2. Right-click a mixer control and choose **Add to** your surface.

You can also choose **Add to a new surface** directly from a control's menu.

![A surface with three faders, a mute button and a compressor's threshold](surface.webp)

A surface can mix controls from anywhere: here, the Vocal, Guitar and Phones
mix faders sit beside Vocal's mute and the threshold of its compressor.

Open **All controls** in the windows menu to find any control on the mixer. It
lists inputs, outputs, buses, DCAs, tracks and the desk's own controls
(**Desk**), with each strip's effects grouped underneath. Type to filter by name or address (the text
identifier used by scripts and the HTTP API), or pick a category with **Show**.
Right-click any row to add it to a surface, map it to MIDI or copy its address.
In a **Stored settings** window, any key that corresponds to a control offers
the same menu on right-click.

Each cell is a **live reference** to its original control. Changes in either
place appear in both. Removing a cell leaves the underlying control intact.

## Arrange the grid

Unlock the surface with the pencil button to move, resize or remove cells.
Set **Columns** and **Rows** to change the grid size. Lock it to use the controls.

Right-click a cell and choose **Display as** to select a suitable widget, such
as a knob, slider or readout. An unavailable control remains greyed.

## Save and remove

Use the surface's settings to change its name and colour. Its arrangement is
saved in the current session; its controls affect the shared mix.

Closing the window keeps the surface. Reopen it from **Surface** in the windows
menu. Removing it there deletes its arrangement after confirmation.
