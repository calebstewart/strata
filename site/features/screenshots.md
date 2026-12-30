# Screenshots and sharing

A screenshot in strata is something to hand on, usually to an agent: it waits on a toast instead of filling a folder. When an app wants your screen, the [palette](palette.md) asks what to share, and a whole project is one of the choices.

## Three keys, one toast

`Mod+Shift+R` picks an area with the pointer, and the screen holds still while you pick. Click a window to take just that window, or press `Esc` to cancel. `Mod+Shift+P` takes the focused monitor and `Mod+Shift+W` the focused window. If you set `Mod` to the [overlay](overlay.md)'s key (Super for both), the shade is up while you hold it, and these two can catch it; a short [hold delay](../../docs/configuration.md#overlay) keeps it out.

The shot isn't saved anywhere yet. It's kept in a temporary file until you log out, and a toast offers what to do with it:

- **Send to agent** opens the project's [agent window](hosted-agents.md) with the image in the reply box.
- **Send to…** turns the palette into a picker of every hosted agent, grouped by project.
- **Save** moves it to `~/Pictures/Screenshots`, never over an existing file.
- **Copy** puts it on the clipboard and deletes the file.

The toast shows even in focus mode. Ignore it, and its buttons still work from the [notification centre](notifications.md).

## When an app takes one

A screenshot button in Firefox, a Flatpak app or `Print` in a GNOME app is taken the way strata's own keys take one: the same pick for an area or a window, or the focused monitor or window. The image goes to the app that asked, not to a toast.

## Share a project, not only a window

When a call in Chromium or OBS asks for your screen, the palette opens marked **SHARE**, with these choices:

- **Screens**: a whole monitor.
- **Projects**: the project's whole workspace. The share follows you from window to window inside the project.
- **Windows**, under their project in its colour, with the app that's asking marked.
- **A region…**: draw it next.

Tick **Let *app* share this again without asking** in the footer, and its next share of the same thing starts without the picker.

## Toasts wait while you share

While any share runs, no toast appears, not even a critical one, so nothing private pops up in front of a call. Notifications still reach the centre and light the status line, and toasts come back when the share stops.

## On macOS

The three keys copy a picture of a region, the screen or a window, with macOS's own capture. Paste it into an agent's reply box with `Cmd+V`. There is no toast, and sharing the screen is macOS's own. See [Screenshots](../../docs/macos.md#screenshots) in the macOS guide.

## In the documentation

- [Screenshots](../../docs/usage.md#screenshots): the keys, every button on the toast, and app screenshots.
- [Sharing the screen](../../docs/usage.md#sharing-the-screen): the picker, and restore tokens.
- [Configuration: Sharing the screen](../../docs/configuration.md#sharing-the-screen): the picker's options.
- [Design: Portals](../../docs/design.md#portals): how app screenshots reach strata.
