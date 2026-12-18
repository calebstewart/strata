# strata

A tiling desktop environment for Hyprland, built around three things: **terminals, browser views and agents**.

Strata organizes everything into **projects**. A project is a git repo together with its terminals, browser tabs and coding agents. There's no permanent bar. Status is shown by a 3px colour-only line, with full detail when you hold Alt. Agents are managed the way windows are: they have states, they ask for your attention when blocked, and they can be approved, reviewed, merged or discarded.

> Status: design phase. Nothing is implemented yet.

## Target

- Linux only, specifically a Framework 13 and a Framework Desktop
- Hyprland (Lua config), NixOS + home-manager
- Alacritty, Chromium and Claude Code

## Documents

- [`docs/design.md`](docs/design.md): the written design (principles, model, architecture, decisions, phases, risks)
- [`docs/design.html`](docs/design.html): the interactive design review, including clickable UI mockups. Open it in a browser.
