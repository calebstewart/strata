# Apps fit in

The apps you already use work with strata without any setup. They take its colours, they ask for the camera and for global keys on one card, they pick files in the palette, and the status line shows when they're using your camera, microphone or screen.

Linux only. macOS has permissions, file dialogs and menu bar items of its own, which strata [leaves alone](../../docs/macos.md#left-to-macos).

## They ask on one card

When an app wants the camera, or keys that work everywhere (Discord's push to talk, a media player's play/pause), strata shows a card headed by the app's name. `Enter` allows and `Esc` denies. `Enter` only counts half a second after the card appears, so an `Enter` you were typing in a chat doesn't grant the camera.

For keys, the card lists each shortcut with the key the app suggests. A key the keymap or another app already has shows who has it, and can't be ticked until you give it another key.

Allowed keys work in every project, even when the app isn't focused, and strata remembers them, so the app isn't asked again. "App shortcuts…" in the palette lists them all. From there you can give one a new key, or remove it.

## They pick files in the palette

When an app asks for a file (an upload, a Save As), the palette is the dialog, headed by the app's name. It starts in the folder of the project you're in, with the files you picked there last and the ones that just changed at the top, so the screenshot an agent made is one `Enter` away. Type to search the folder or the whole project. The app's filters sit under the line, and `Ctrl+G` jumps to your other projects, Home and Downloads.

## You see what runs in the background

A sandboxed app that stays running after its last window closes is asked about once: always allow it, let it run this time, or stop it. `Enter` and `Esc` both let it run this time, so a stray key never stops an app. The overlay lists the apps running in the background, with what each says it is doing, and Stop in each one's menu.

## Their tray icons work

strata is the system tray. Discord, Steam, Slack, nm-applet and Syncthing show up in the overlay's "In the background" box, one chip per app: a click brings the app back, a right-click opens its menu in the palette, searchable. Every tray item is in the palette too, so the keyboard reaches them all. An app asking for attention gets a dot, not another notification.

## You see what they use

The far right of the status line turns red while an app has your camera or microphone, or is sharing your screen. Hover the line to see who: "Microphone: Discord", "Screen: Chromium · Mic: Discord". Every app counts, sandboxed or not, and muting the microphone dims the segment.

## They follow your palette

strata tells apps whether your palette is light or dark, and gives them its accent. libadwaita apps take the nearest of their accents, Firefox takes it as it is, and Chromium follows light or dark. A home-manager switch to a new palette reaches apps that are already open, without restarting them. Turn on reduced motion, and apps that support it calm down too.

## In the documentation

- [App shortcuts](../../docs/usage.md#app-shortcuts): approving, rebinding and removing keys.
- [Choosing a file](../../docs/usage.md#choosing-a-file): where it starts, paths, saving, filters.
- [Apps in the background](../../docs/usage.md#apps-in-the-background): the card and the list.
- [The tray](../../docs/usage.md#the-tray): chips, menus, and keeping an item out.
- [Camera, microphone, screen and location in use](../../docs/usage.md#camera-microphone-screen-and-location-in-use): what lights the segment, and what can't.
- [Configuration: Look](../../docs/configuration.md#look) and [Portals](../../docs/configuration.md#portals): the palette, and your own routes.
- [Design: Portals](../../docs/design.md#portals): which portals strata serves, and why.
