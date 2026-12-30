# Layout

strata places a project's windows by what they are. The agent window takes the main area on the left, and the project's designs, terminals and other windows share a column beside it. A new window lands where you expect it, and nothing you are working in moves to make room.

Linux only. On a Mac, AeroSpace tiles the windows, with [much the same keys](../../docs/macos.md#keys).

## A place for each kind

The side column keeps designs first, then terminals, then everything else. A new window joins the end of its kind's group, and `Mod+Shift+J` and `Mod+Shift+K` reorder the column to taste. `Mod+-` and `Mod+=` give the agent window more or less of the width, and `Mod+Shift+H` swaps the focused side window into the main area, and back.

## A small screen: one at a time

On a laptop, `layout.sideVisible = 1` shows one side window at a time, at full height. The others wait just past the screen's edges, in the column's order, at the size they will have. `Mod+J` and `Mod+K` scroll the column: the windows shown slide up or down together, and the next one slides in beside them.

A new window takes the slot, but the window you are typing in is never moved off-screen: a design that opens while you work in a terminal waits its turn.

## A badge for what waits

While windows wait off-screen, a small glass badge in the top right corner says how many: "+2". It takes no clicks and no focus, so it never gets in the way, and it fades while the pointer is over it so you can read what is beneath.

## In the documentation

- [Layout](../../docs/usage.md#layout): where windows go, the keys, and how waiting windows and the badge behave.
- [`layout` options](../../docs/configuration.md#general): `layout.enable`, `layout.ratio` and `layout.sideVisible`.
- [Design: Shell](../../docs/design.md#shell): why it is a Lua layout, and what it cannot do.
