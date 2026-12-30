# Spaces

Some things belong to no project: your chats, the browser you read in, a quick shell. strata gives each a key that drops it over whatever you're working on, and the same key puts it away again.

## Comms, research and your own

- **Comms** (`Mod+C`) holds your Signal and Discord windows side by side. The apps you list can start at login.
- **Research** (`Mod+R`) is Chromium with a profile of its own, kept across reboots. If you closed it, the key starts it again.
- **Media** (`Mod+S`), when you turn it on, is Spotify, started on the first press.
- **Your own**: name a space, give it a key, the windows it holds and the apps it starts. It works like the others.

A space slides over the current project on the focused monitor. `Esc` closes it and takes you back to where you were. Everywhere else, `Esc` reaches the app as usual.

## A scratch terminal per project

`` Mod+` `` drops a terminal over the project, the way the palette opens: a glass box near the top of the screen over a dimmed desktop. Press it again, or click outside it, to hide it.

Hiding it doesn't close it. The shell, its history and anything running in it are still there next time. Each project has its own, started in the project's root, and outside a project (or over comms and research) one shared scratch opens in your home directory. `Esc` goes to the terminal, so vim and fzf work as usual, and `exit` closes it for good.

## On macOS

Comms, research, media and your own spaces have the same keys. A space takes the project's place on the monitor instead of sliding over it, and its key again goes back; `Esc` doesn't. Research is Google Chrome with your own profiles, and comms has no apps until you name them.

There is no scratch terminal: `` Option+` `` is the overlay's key there. See [Spaces](../../docs/macos.md#spaces) in the macOS guide.

## In the documentation

- [Spaces](../../docs/usage.md#spaces) and [Scratch terminal](../../docs/usage.md#scratch-terminal): what each key does.
- [Configuration: Spaces](../../docs/configuration.md#spaces) and [Scratch terminal](../../docs/configuration.md#scratch-terminal): the apps and classes.
- [Design: Principles](../../docs/design.md#principles): "Projects, plus a few spaces".
