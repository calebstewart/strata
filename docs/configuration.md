# Configuration

Every option lives under `programs.strata` in home-manager, but for the [session entry](#session), the [boot splash](#boot-splash) and the [charge limit](#power), which are set system-wide. The defaults below come from the module (`nix/hm/`), and its option descriptions have the details.

```nix
programs.strata = {
  enable = true;
  colors = config.colorScheme.palette;  # any base16 palette
  modifier = "SUPER";
  layout.sideVisible = 1;  # a small screen: one side window at a time
  ui.scale = 1.25;
  lock.fingerprint.enable = true;
  idle.suspendAfter = null;
  binds.close-window.key = "W";
};
```

## General

| Option | Default | |
|---|---|---|
| `enable` | `false` | The daemon, CLI and UI |
| `modifier` | `"ALT"` | `SUPER`, `ALT`, `CTRL` or `SHIFT`; the `Mod` of every strata key. Alt leaves Super to the [overlay](#overlay) |
| `layout.enable` | `true` with Hyprland's Lua config | strata's layout, placing windows [by kind](usage.md#layout): the agent window on the left, its designs, terminals and other windows in a column beside it. A Lua layout, so it needs the Lua config. Off, `general.layout` is your Hyprland config's, and the window keys focus and move by direction |
| `layout.ratio` | `0.6` | The agent window's share of the width once anything is beside it (0.2 to 0.8); `Mod+-` / `Mod+=` change it per project until Hyprland restarts |
| `layout.sideVisible` | `0` | How many windows the side column shows at once: `0` stacks them all; `1`, for a small screen, shows one at full height, the rest a key away |
| `ui.scale` | `1.0` | Scale of strata's own UI, on top of the monitor's scale, which is [yours to set](#monitors-and-input) |
| `ui.reducedMotion` | `false` | Nothing in strata moves (no slides, scaling or growth; the agent pulse and spinner stand still), though it still fades. Apps are told too, through the Settings portal's `reduced-motion` |
| `systemd.autostart` | `true` | Start `strata.target` with the graphical session; off to start it by hand |
| `systemd.xdgAutostart` | `false` | Run XDG autostart entries (`~/.config/autostart`, `/etc/xdg/autostart`) at login, by starting `xdg-desktop-autostart.target` with `strata.target`. Off, an app's request to [start at login](usage.md#apps-in-the-background) has no effect |
| `hyprland.enable` | Hyprland's `enable` | Write strata's gaps, borders, layout, colours and binds into home-manager's Hyprland config; not [monitors or input](#monitors-and-input) |
| `screenshots.dir` | `~/Pictures/Screenshots` | Where a [screenshot](usage.md#screenshots)'s Save puts it; made if missing, never overwriting a file |
| `recordings.dir` | `~/Videos/Recordings` | Where a [screen recording](usage.md#screen-recordings)'s Save puts it; made if missing, never overwriting a file |
| `recordings.audio` | `"none"` | The sound a [screen recording](usage.md#screen-recordings) offers first: `"none"`, `"mic"`, `"system"` or `"both"` (one track); `strata record` uses it unless given `--audio` |
| `recordings.showKeys` | `true` | A [screen recording](usage.md#the-keys-you-press)'s pick starts with its Keys chip on: strata's binds pressed show in a corner of the video. Lua config only |
| `recordings.maxMinutes` | `30` | The longest a [screen recording](usage.md#screen-recordings) runs before it is stopped and offered |

## Look

| Option | Default | |
|---|---|---|
| `colors` | Catppuccin Mocha | base16 palette (`base00`–`base0F`, hex without `#`). Every colour comes from it: the shell, lock screen, Hyprland borders, Alacritty, and GTK and Qt apps ([Other apps' theme](#other-apps-theme)) |
| `fonts.sans.family` / `.package` | `"Inter"` / `pkgs.inter` | UI font. A `package` of `null` installs nothing |
| `fonts.mono.family` / `.package` | `"JetBrains Mono"` / `pkgs.jetbrains-mono` | Monospace font |

`palette` was this option's name before: a config that still sets `palette.base00` to `base0F` fails evaluation with a pointer to `colors`. `palette.hideActions` is the command palette's ([Palette](#palette)).

Apps follow the palette through the Settings portal ([Portals](design.md#portals)): light or dark (light when `base00` is brighter than `base05`) and the accent (`base0D`). A home-manager switch tells open apps, without restarting them.

With `programs.alacritty.enable`, strata sets Alacritty's colours and font as defaults. Your own `colors.*` and `font.*` settings win. strata does not turn Alacritty on itself.

### Other apps' theme

GTK 3 and 4, Qt, hyprtoolkit, the cursor and the icon theme follow the palette too, so other apps' windows are drawn in strata's colours. This is on by default, and it turns home-manager's `gtk.enable` and `qt.enable` on.

**When you update to it:** home-manager now writes `~/.config/gtk-3.0/gtk.css` and `settings.ini`, the same two under `gtk-4.0`, `~/.gtkrc-2.0`, `~/.config/qt6ct/qt6ct.conf`, `~/.config/hypr/hyprtoolkit.conf` and, for the cursor, `default/index.theme` and `Adwaita` under both `~/.icons` and `~/.local/share/icons` (with `theme.qt.qt5`, `~/.config/qt5ct/qt5ct.conf` too; with hyprqt6engine, `~/.config/hypr/hyprqt6engine.conf` in place of qt6ct's). If you keep one of these by hand, the switch stops ("would be clobbered") until you move it away, or turn that part off. With another theming module (Stylix, catppuccin/nix), turn one of the two off. `theme.enable = false` sets none of this, as before.

| Option | Default | |
|---|---|---|
| `theme.enable` | `true` | Everything in this section |
| `theme.gtk.enable` | `true` | GTK 3 uses the adw-gtk3 theme (`adw-gtk3-dark` on a dark palette). GTK 4 and libadwaita use no theme. Both get libadwaita's named colours from the palette in `gtk.css`: the window, views, sidebars, cards, popovers, the accent, and the destructive, success, warning and error colours. dconf's `org/gnome/desktop/interface` gets `color-scheme`, `gtk-theme`, `icon-theme`, `cursor-theme` and `cursor-size`; writing dconf needs the dconf service, as for [sounds](#sounds) |
| `theme.qt.enable` | `true` | A Qt platform theme with the Fusion style and a colour scheme from the palette. Sets `QT_QPA_PLATFORMTHEME` for the session, in Hyprland's `env` too. Qt's fonts are left as they were |
| `theme.qt.engine` | `"qt6ct"` | The platform theme. `"hyprqt6engine"` is Hyprland's own, for Qt 6 only; it is not in nixpkgs, so it needs `theme.qt.package`. Its settings go to `~/.config/hypr/hyprqt6engine.conf` |
| `theme.qt.package` | `null` | The hyprqt6engine package, as its own flake builds it |
| `theme.qt.qt5` | `false` | Theme Qt 5 apps too, through qt5ct, which brings Qt 5's libraries along. With `engine = "qt6ct"` only |
| `theme.hyprtoolkit.enable` | `true` | `hypr/hyprtoolkit.conf` from the palette and `fonts`, for Hyprland's own dialogs and hyprtoolkit apps |
| `theme.cursor` | `{ package = pkgs.adwaita-icon-theme; name = "Adwaita"; size = 24; }` | The cursor theme, set through `home.pointerCursor`, and in Hyprland's `env` and systemd's user environment. `null` leaves the cursor alone |
| `theme.icons` | `{ package = pkgs.papirus-icon-theme; name = { dark = "Papirus-Dark"; light = "Papirus-Light"; }; }` | The icon theme, for GTK, Qt and hyprtoolkit. `null` leaves icons alone |

A `name` is a string, or `{ dark = …; light = …; }` to pick by the palette. Neither the cursor nor the icons are recoloured from the palette.

Every setting is a default, so home-manager's own options win where you set them: `gtk.theme` or `gtk.gtk3.theme`, `gtk.iconTheme`, `gtk.gtk3.extraCss` and `gtk.gtk4.extraCss` (yours replaces strata's colours), `home.pointerCursor.*`, `qt.platformTheme`. An icon theme or a cursor you set there also reaches Qt, hyprtoolkit, dconf and Hyprland. A `qt.qt6ctSettings` key of your own joins strata's. With a `qt.platformTheme` or a `qt.style.name` of your own, strata writes no Qt settings.

The cursor is read from `home.pointerCursor` alone, and a cursor you name there keeps home-manager's size (32) unless you set one. If you set yours elsewhere (`gtk.cursorTheme`, or `XCURSOR_THEME` in Hyprland's `env`), move it to `home.pointerCursor` or set `theme.cursor = null`, or the two will disagree.

```nix
programs.strata.theme = {
  icons = {
    package = pkgs.adwaita-icon-theme;
    name = "Adwaita";
  };
  qt.qt5 = true;
};
```

What a palette change reaches without restarting apps:

| | After a home-manager switch |
|---|---|
| Light or dark and the accent, through the portal and dconf | Open apps |
| GTK's colours (`gtk.css`) | Apps started afterwards: GTK reads its stylesheet once |
| Qt's colours with qt6ct | Open apps, a few seconds later: qt6ct watches its settings |
| Qt's colours with hyprqt6engine, hyprtoolkit, icons | Apps started afterwards |
| The cursor | The next login |

So after going from a dark palette to a light one, a GTK app that was open is light with the old colours until it is restarted.

Not covered: KDE apps (Dolphin, Okular) take some colours from `kdeglobals`, which qt6ct does not set, so parts of them keep Breeze's. Chromium and Electron apps follow only the portal's light or dark and accent.

## Monitors and input

strata sets no monitor or input settings: a monitor's mode, position and scale, the keyboard layout and its options, the touchpad, how focus follows the mouse. They stay in your Hyprland config, in `wayland.windowManager.hyprland.settings`, as Hyprland's docs describe them ([monitors](https://wiki.hypr.land/configuring/core/monitors/), [input](https://wiki.hypr.land/configuring/core/config-options/), [devices](https://wiki.hypr.land/configuring/core/devices/)). strata only reads what you set: each monitor keeps its own projects, known by its make, model and serial ([Two monitors](usage.md#two-monitors)).

Name a monitor by `desc:` and its description, the `description:` line of `hyprctl monitors`, so it keeps its settings whichever port or dock it is plugged into. End with a rule for any other monitor. A keyboard of its own goes in a `device` entry, by its name from `hyprctl devices`.

With the Lua config (`configType = "lua"`, which strata's layout needs):

```nix
wayland.windowManager.hyprland.settings = {
  monitor = [
    { output = "desc:Dell Inc. DELL U2723QE 8XK2"; mode = "3840x2160@60"; position = "0x0"; scale = 1.5; }
    { output = "eDP-1"; mode = "preferred"; position = "auto-right"; scale = 1.25; }
    { output = ""; mode = "preferred"; position = "auto"; scale = "auto"; }  # any other
  ];
  config.input = {
    kb_layout = "us,de";
    kb_options = "caps:escape";
    follow_mouse = 1;
    touchpad.natural_scroll = true;
  };
  device = [
    { name = "zsa-technology-labs-moonlander-mark-i"; kb_layout = "us"; kb_variant = "intl"; }
  ];
};
```

With the hyprlang format, a monitor is one string and `input` is at the top level:

```nix
wayland.windowManager.hyprland.settings = {
  monitor = [
    "desc:Dell Inc. DELL U2723QE 8XK2, 3840x2160@60, 0x0, 1.5"
    "eDP-1, preferred, auto-right, 1.25"
    ", preferred, auto, auto"  # any other
  ];
  input = {
    kb_layout = "us,de";
    kb_options = "caps:escape";
    follow_mouse = 1;
    touchpad.natural_scroll = true;
  };
  device = [
    { name = "zsa-technology-labs-moonlander-mark-i"; kb_layout = "us"; kb_variant = "intl"; }
  ];
};
```

[`ui.scale`](#general) scales strata's own surfaces on top of a monitor's scale; it does not replace it.

For a monitor plugged in once (a projector, a TV), the palette mirrors, extends, scales or turns it off until it is unplugged, and copies the line that keeps it here, without a rebuild ([A projector or TV](usage.md#a-projector-or-tv)). With more than one layout in `kb_layout`, a pill names the layout when it changes, and the palette and an opt-in `keyboard` tile switch it ([Keyboard layouts](usage.md#keyboard-layouts)). Touchpad settings have no such switch: they stay here.

## Keys

| Option | Default | |
|---|---|---|
| `keymap.enable` | `true` | Window, column, project and session keys. Feature keys stay when it is off |
| `binds.<name>.key` | per bind | Hyprland key name (`C`, `Space`, `Return`, `XF86AudioMute`) |
| `binds.<name>.mods` | `[ modifier ]` | Modifiers; empty for none |
| `binds.<name>.enable` | `true` | `false` drops that bind |
| `binds.<name>.flags` | `[ ]` | `release`, `ignoreMods`, `nonConsuming`, `autoConsuming`, `locked`, `repeating` |
| `binds.<name>.lua` / `.hyprlang` | | The dispatcher, for a bind of your own |

The bind names are in [usage.md](usage.md#keys).

## Spaces

| Option | Default | |
|---|---|---|
| `spaces.escape` | `true` | `Esc` closes a shown space (Lua config only); each space can opt out with its own `.escape` |
| `spaces.comms.enable` / `.key` | `true` / `"C"` | The comms space |
| `spaces.comms.classes` | `signal`, `vesktop`, `equibop`, `legcord`, `discord` | Window classes placed in comms |
| `spaces.comms.apps` | `{ }` | Apps started at login, each in its own unit `app-<appId>.service`: `name = command`, or `name = { command; appId; autostart; environment; }` when the desktop id differs from the name, the app should start only on the key (`autostart = false`, with `startOnToggle`), or its unit needs environment variables |
| `spaces.research.enable` / `.key` | `true` / `"R"` | The research space |
| `spaces.research.package` | `programs.chromium`'s, else Chromium | The research browser |
| `spaces.research.dataDir` | `$XDG_DATA_HOME/strata/research-chromium` | Its profile |
| `spaces.research.extraArgs` | `[ "--restore-last-session" ]` | More Chromium arguments |
| `spaces.research.autostart` | `true` | Start it at login |
| `spaces.research.startOnToggle` | `true` | Start it, and `research.apps`, when the key is pressed |
| `spaces.media.enable` / `.key` | `false` / `"S"` | The media space, with Spotify |
| `spaces.media.classes` | `[ "spotify" ]` | Window classes placed in media |
| `spaces.media.apps` | `spotify`: `pkgs.spotify`, `autostart = false`, `NIXOS_OZONE_WL=1` | Spotify is unfree: allow it, or set `media.apps.spotify.command`. It starts on the first `Mod+S`, natively on Wayland |
| `spaces.custom.<name>` | `{ }` | A space of your own, `special:<name>`, bound as `binds.space-<name>` |

Every space, the built-in ones and yours, has the same options: `enable`, `key` (`null` binds nothing), `classes`, `apps`, `startOnToggle` (start the space's apps when its key is pressed) and `escape`. A class or an app id may be in one space only. A custom space is on once you define it, has no key until you give it one, and its name is lowercase letters, digits and `-` (not `comms`, `research`, `media`, nor one starting with `strata-`):

```nix
programs.strata.spaces.custom.notes = {
  key = "B";
  classes = [ "obsidian" ];
  apps.obsidian = lib.getExe pkgs.obsidian;
};
```

On macOS these options take bundle identifiers, and have other defaults: see [Spaces on macOS](#spaces-on-macos).

## Scratch terminal

| Option | Default | |
|---|---|---|
| `scratch.enable` / `.key` | `true` / `"grave"` | The [scratch terminal](usage.md#scratch-terminal) |
| `scratch.class` | `"strata-scratch"` | Its window class, which the window rules match. Must differ from your other terminals' |
| `scratch.args` | `-o window.opacity=0.78 -o window.padding.x=16 -o window.padding.y=12` | Further terminal arguments: the glass and padding, as Alacritty overrides |
| `scratch.backend` | `"alacritty"` | What the scratch is. `"panel"` (experimental) is a [panel the shell draws](usage.md#as-a-panel-experimental), its shells in tmux; `class` and `args` are then unused |
| `scratch.panel.package` | strata's `strata-qmltermwidget` | The panel's terminal item, a QML plugin. Must be built against the Qt of `quickshellPackage` |
| `scratch.panel.tmuxPackage` | `pkgs.tmux` | The tmux that holds the panel's shells |

## Terminals

| Option | Default | |
|---|---|---|
| `terminal.package` | `pkgs.alacritty` | The terminal strata opens and restores. It is run as `<exe> --working-directory <dir> [-e <cmd>]` |
| `terminal.appId` | the desktop id of a known `terminal.package` (`Alacritty`, `foot`, `com.mitchellh.ghostty`, `kitty`, `org.wezfurlong.wezterm`), else its package name | The terminal's desktop file id: strata's terminals run in `app-<id>-<random>.scope`, so portals see the terminal's id |
| `terminal.restoreCommands` | `nvim`, `vim`, `hx`, `less`, `man`, `htop`, `btop`, `top` | Programs restarted when a project's terminals are restored |

## Projects

| Option | Default | |
|---|---|---|
| `projects.firstOpen` | `[ "agents" ]` | What a project opens with when it has nothing in it: no saved terminals and no windows, shown or hidden. A list, in order, of `"agents"` (its [agent window](agents.md#agent-window)), `"terminal"` (a terminal at its root), `{ app = "obsidian"; }` (an installed app by its desktop id, started in its root, in the terminal if its entry says so) and `{ command = [ "firefox" "--new-window" ]; }` (a program started in its root, not in a terminal). `[ ]` opens nothing. A project's own list wins (the palette's "*project* opens with…" or `strata project first-open`); it picks from the agent window, a terminal and installed apps, so a command is set here. Home opens with nothing |

```nix
# A terminal and an editor instead of the agent window.
programs.strata.projects.firstOpen = [ "terminal" { app = "code"; } ];
# Anything more involved, as a command:
programs.strata.projects.firstOpen = [ "agents" { command = [ "firefox" "--new-window" "http://localhost:3000" ]; } ];
```

## Overlay

The key that shows the [overlay](usage.md#status-line-and-overlay), how long it is held first, and which sliders and tiles the shade shows, in what order:

```nix
programs.strata.overlay = {
  key = "SUPER";
  holdDelay = 0;
  sliders = [ "volume" "brightness" ];
  tiles = [ "network" "keep-awake" "power-mode" "spend" "bluetooth" ];
};
```

| Option | Default | |
|---|---|---|
| `overlay.key` | `"SUPER"` | `SUPER`, `ALT`, `CTRL` or `SHIFT`: the key held for the shade (the left one, bound as `binds.overlay`). Apart from `modifier`: by default shortcuts are on Alt and the overlay on Super |
| `overlay.holdDelay` | `0` | Milliseconds the key is held before the shade shows; 0 shows it at once |
| `overlay.sliders` | `[ "volume" "sounds" "mic" "brightness" "external" ]` | The sliders, in order, in one row of at most 4. `sounds` is strata's own sound level. With a mic and a backlight the first four fill the row, so an external slider shows only if one of them is left out. `[ ]` leaves out the row |
| `overlay.tiles` | `[ "network" "bluetooth" "keep-awake" "timers" "spend" "power-mode" "charge-limit" "night-light" "location" "external" ]` | The toggle tiles, in order. `[ ]` leaves only the sliders. `vpn` and `keyboard` (the keyboard layout, with more than one) are not in the default |

The key still reaches apps and binds while it is held, so with no delay any chord on it (a Hyprland bind, a launcher) shows the shade for as long as the key is down. A delay of about 300 ms keeps quick chords from showing it. Set one when `overlay.key` is the same key as `modifier` (`modifier = "SUPER"` with the default key), or every strata shortcut shows the shade, and a screenshot taken with `Mod+Shift+P` or `Mod+Shift+W` can catch it.

**Changed:** `modifier` used to default to Super, and the overlay was held on `modifier` after 300 ms. Now `modifier` defaults to Alt, and the overlay has its own key, Super, and shows at once. A home that left `modifier` at its default has its shortcuts move from Super to Alt; set `modifier = "SUPER"` to keep them (and `overlay.holdDelay = 300`, since the overlay is then on the same key). A home with `modifier = "ALT"` keeps its shortcuts and gets the overlay on Super; for the old overlay too:

```nix
programs.strata.overlay = {
  key = "ALT";
  holdDelay = 300;
};
```

Each name can appear once. Apps can add tiles of their own over D-Bus ([External tiles](external-tiles.md)). `external:<app-id>/<tile-id>` places that tile (in `sliders` for a slider tile) and approves it without asking, unless [`permissions.tiles`](#app-permissions) says `false` for it. `external` stands for every other tile you approved, in name order. Without it, only the external tiles you name show.

| Slider | | Drops out when |
|---|---|---|
| `volume` | Volume | never (`--` without PipeWire) |
| `mic` | Mic | PipeWire runs and there is no input |
| `brightness` | Brightness | there is no backlight |

| Tile | | Drops out when |
|---|---|---|
| `network` | Wi-Fi, or the wired network | never (`--` without NetworkManager) |
| `bluetooth` | Bluetooth | there is no adapter |
| `keep-awake` | Keep awake | never (`--` without strata-core) |
| `timers` | Timer, Alarm or Timers · 2 | no [timer or alarm](usage.md#timers-and-alarms) is running |
| `spend` | Spend · week | never |
| `power-mode` | Power mode | power-profiles-daemon is missing |
| `charge-limit` | Charge limit | the battery has no limit |
| `vpn` | VPN (not in the default) | NetworkManager has no saved VPN or WireGuard connection (`--` without NetworkManager or strata-core) |
| `night-light` | Night light | [`nightLight.enable`](#night-light) is off (`--` without strata-core or hyprsunset) |
| `location` | Location | there is no GeoClue on the system ([Location](#location); `--` without strata-core, or while GeoClue refuses strata's agent) |

Tiles fill rows of four in list order. The last row never holds a tile alone: five tiles are laid out 3 + 2. The tiles in a row share its width. When a tile's device is missing, the next tile in the list takes its place. The shade shows at most 8 tiles (two rows), so you can list more than that: on a machine that lacks some of the devices, the extra names fill in.

Taking a tile out of the shade leaves its palette actions ("Turn Bluetooth off").

## Desktop

The widgets on an [empty desktop](usage.md#the-empty-desktop), and their order:

```nix
programs.strata.desktop.widgets = [ "clock" "agenda" "agents" ];
```

| Option | Default | |
|---|---|---|
| `desktop.enable` | `true` | Widgets on a workspace with no windows. They sit on the [wallpaper](#wallpaper), strata's or your own |
| `desktop.widgets` | `[ "clock" "weather" "agenda" "agents" "issues" "projects" "system" "media" ]` | The widgets, in order, filling a column at each edge of the screen |

| Widget | | Drops out when |
|---|---|---|
| `clock` | The time and date | never |
| `weather` | Now, today's high and low, the next hours, and when rain is coming | [`weather.enable`](#weather) is off or no `location` is set |
| `agenda` | Today's and tomorrow's events | no [calendar](usage.md#calendar) is set up |
| `agents` | Agents, waiting ones first; on a project's workspace, that project's | never |
| `issues` | A project's open pull requests, with their checks, and open issues, read from GitHub while it shows | on Home, and for a project whose `origin` is not on github.com or with no GitHub token |
| `projects` | Every project, to open with a click, with its open issue and pull request counts | on a project's workspace (it is Home's) |
| `system` | CPU and memory | never |
| `media` | Now playing | no player plays or is paused |

The list is split into a left and a right column, each a run of the list, as evenly as the widgets' heights allow. Widgets that do not fit drop out from the end. Each name can appear once.

### Wallpaper

strata draws no background until you give it an image:

```nix
programs.strata.wallpaper = {
  image = ./wall.png;
  mode = "fill";
};
```

It then runs swaybg as `strata-wallpaper.service`, with the image on every monitor, under the desktop widgets. A new image or mode applies at the next home-manager switch. With `image` unset there is no unit, so a wallpaper daemon of your own (hyprpaper, swaybg, swww) is left alone; do not run one beside strata's.

| Option | Default | |
|---|---|---|
| `wallpaper.image` | `null` | The image, as a path. `null`: no wallpaper from strata. A Nix path (`./wall.png`) is copied to the store; a string (`"/home/me/wall.png"`) is read where it is, at login |
| `wallpaper.mode` | `"fill"` | `fill` (cover the screen, cropping), `fit` (the whole image, with bars), `center` (unscaled), `tile` or `stretch` |
| `wallpaper.color` | `colors.base00` | The colour behind the image, hex without `#`: the bars of `fit` and `center`, and the whole screen when the image cannot be read |
| `wallpaper.package` | `pkgs.swaybg` | The swaybg to run |

### Weather

The `weather` widget is off until you turn it on and say where you are. The same location gives [night light](#night-light) its sunset and sunrise, which sends nothing anywhere.

```nix
programs.strata.location = { latitude = 51.5; longitude = -0.1; };
programs.strata.weather.enable = true;
programs.strata.weather.units = "imperial";  # °F; the default is "metric", °C
```

| Option | Default | |
|---|---|---|
| `location` | `null` | `{ latitude; longitude; }` in degrees (south and west negative), or `"geoclue"` to ask GeoClue ([Location](#location)). `null`: no weather, and night light uses the main city of the system's time zone. Replaces `nightLight.location`, which now fails the build |
| `weather.enable` | `false` | The weather widget, and its requests to Open-Meteo. Needs `location`: on without one, the build warns and nothing is fetched |
| `weather.units` | `"metric"` | `"metric"` (°C) or `"imperial"` (°F) |

**What is sent, and to whom.** strata-core asks [Open-Meteo](https://open-meteo.com) (`api.open-meteo.com`) for the forecast. Nothing is sent unless `weather.enable` is on and `location` is set. Then the request is one HTTPS GET, and this is all of it:

```
https://api.open-meteo.com/v1/forecast?latitude=51.5&longitude=-0.1
  &current=temperature_2m,weather_code,is_day
  &hourly=temperature_2m,weather_code,precipitation_probability,is_day
  &daily=temperature_2m_max,temperature_2m_min
  &forecast_days=2&timezone=auto&timeformat=unixtime
  [&temperature_unit=fahrenheit, with "imperial"]
```

- **Your coordinates, rounded to 0.1°** (about 11 km) by strata-core, however precisely you set them.
- **The fields wanted and the unit.** `timezone=auto` has Open-Meteo pick the time zone from the coordinates, so your system's zone is not sent.
- **No key, account, cookie or identifier.** The `User-Agent` is `strata`.
- **What any server sees:** your IP address and the time of the request. strata can't hide those; a VPN can.

It is sent only while the weather card shows (on a workspace with no windows, on any monitor, with `weather` in `desktop.widgets`): when it appears and the last forecast is over 30 minutes old, then every 30 minutes while it stays. A failed request is tried again after 5 minutes, while the card shows. Nothing is sent while windows, comms, research or the lock screen cover the desktop. `strata weather` reads the last forecast without sending anything; `strata weather --refresh` asks again at once.

With `location = "geoclue"`, the coordinates are GeoClue's answer, asked for once an hour at city accuracy; what GeoClue itself sends to find you depends on its [source](#location). Until it first answers, the card shows the last forecast it had.

The last forecast is kept in strata-core's database, with the rounded coordinates it was for, so the card has something to show straight after login. It is deleted when `location` is unset or changed. After 2 hours without a new one, the card shows its age ("as of 07:10 · offline"). Open-Meteo's free API is for non-commercial use; see its terms.

## Palette

```nix
programs.strata.palette.hideActions = [ "firefox" ];
```

| Option | Default | |
|---|---|---|
| `palette.hideActions` | `[ ]` | Desktop ids (the file's name without `.desktop`) whose desktop actions the [palette](usage.md#palette) does not list. The app's own row stays. Every entry's actions are listed otherwise, a hidden (`NoDisplay=true`) entry's too |

## Tray

```nix
programs.strata.tray.hidden = [ "nm-applet" ];
```

| Option | Default | |
|---|---|---|
| `tray.hidden` | `[ ]` | Tray items the overlay's "In the background" box leaves out, by the app id strata found for them or the item's own id, as `strata tray list` shows them (case insensitive). The palette still lists them |

## Lock and idle

| Option | Default | |
|---|---|---|
| `lock.enable` | `true` | strata's lock screen. Turn it off if another locker answers logind |
| `lock.fingerprint.enable` | `false` | fprintd through PAM; the host must run fprintd |
| `lock.gnomeKeyring.enable` | `false` | Unlock the login keyring with the typed password. Needs gnome-keyring on the system, with its secrets component started at login: [see below](#the-login-keyring) |
| `lock.gnomeKeyring.lockOnSleep` | `true` | Lock the login keyring before every sleep. The first unlock after a resume needs the password, not a fingerprint. Applies only with `lock.gnomeKeyring.enable` |
| `lock.systemStatus.enable` | `true` | Battery and network in the lock screen's footer |
| `lock.agenda.enable` | `false` | The next three events at the top right of the lock screen ([calendar](usage.md#calendar)). Anyone at the locked machine can read it |
| `lock.agenda.show` | `"busy"` | How much the lock screen's agenda shows. `"busy"`: times and the calendar's name, never titles, and no all-day events. `"titles"`: times and titles, with at most one all-day event. strata-core sends the lock only that much |
| `lock.desktopFade.enable` | `false` | Fade the lock screen in from the live desktop and back out. Sets Hyprland's `misc:session_lock_xray`: the desktop can show wherever there is no lock surface, e.g. after a lock screen crash |
| `lock.command` | (read-only) | Locks now. [`session.startLocked`](#session) passes it as Hyprland's `--locked-cmd` to start locked |
| `idle.lockAfter` | `180` | Seconds idle before locking, or `null`. strata runs the idle chain itself (`strata-idled`); `services.hypridle` must stay off, and `idle.enable` is gone |
| `idle.screenOffAfter` | `300` | Seconds before the screens turn off, or `null` |
| `idle.suspendAfter` | `600` | Seconds before suspending, or `null` |
| `idle.suspendCommand` | `"systemctl suspend"` | Also used by the palette's Suspend |
| `battery.low` | `20` | Battery percentage for one low-battery notification, on battery only, once per discharge. `0`: off |
| `battery.critical` | `10` | Battery percentage for a critical notification that stays until dismissed (or the battery charges). `0`: off |
| `battery.criticalAction` | `"none"` | `"suspend"` or `"hibernate"` a minute after the critical notification, if still on battery. Never while charging |
| `battery.powerSaver` | `20` | Battery percentage at which strata switches to [Power saver](usage.md#status-line-and-overlay) on battery, and back to the profile before it on plugging in or 5 points above. A profile you pick in between is kept. Needs power-profiles-daemon. `0`: off |

### The login keyring

`lock.gnomeKeyring.enable` hands the typed password to `pam_gnome_keyring`, which needs the system's gnome-keyring daemon with its secrets component already running. The daemon PAM starts at login does not start that component by itself. Until something asks for `org.freedesktop.secrets`, an unlock is refused as if the password were wrong. That is the first unlock after an autologin that starts locked. strata's NixOS module starts the component before the graphical session:

```nix
# configuration.nix, or the system's modules in a flake
imports = [ strata.nixosModules.default ];
programs.strata.gnomeKeyring.enable = true;
```

| Option (NixOS) | Default | |
|---|---|---|
| `gnomeKeyring.enable` | `false` | Turns on `services.gnome.gnome-keyring.enable` (as a default) and adds `gnome-keyring-secrets.service`, a user unit that runs `gnome-keyring-daemon --start --components=secrets` before `graphical-session.target` |

With home-manager as a NixOS module, strata warns when `lock.gnomeKeyring.enable` is on and the system does not set this option, even if it runs gnome-keyring another way. Standalone home-manager cannot see the system, so nothing warns there: set the NixOS option yourself, or on another distribution start the secrets component the same way before the session.

## Session

How the session starts. See [logging in](usage.md#logging-in).

| Option | Default | |
|---|---|---|
| `session.startLocked` | `false` | Start the session locked, with strata's lock screen (Hyprland's `--locked-cmd`). For an autologin; behind a display manager it asks for the password a second time. Needs `lock.enable`, `systemd.autostart` and home-manager's Hyprland systemd integration, which start the lock screen, and Hyprland 0.56 or later |
| `session.command` | (read-only) | Starts the session: `start-hyprland` (Hyprland 0.53 or later) with `--path` naming home-manager's Hyprland, or the `start-hyprland` on `PATH` when `wayland.windowManager.hyprland.package` is `null`. Also linked at `~/.config/strata/session` |

The login entry is the system's. Import strata's NixOS module into the system configuration:

```nix
# configuration.nix, or the system's modules in a flake
imports = [ strata.nixosModules.default ];
programs.strata.session.enable = true;
```

| Option (NixOS) | Default | |
|---|---|---|
| `session.enable` | `false` | Add a `strata` session to the display manager's list, and turn `programs.hyprland.enable` on. The session runs the user's `~/.config/strata/session`; a user without one cannot log in to it |
| `session.command` | (read-only) | What the `strata` session runs, for a greetd `initial_session` |

## Boot splash

A boot splash in strata's colours, from the NixOS module: the lock screen's background, a 3px accent line along the top with a band sweeping along it while the machine boots, and, for an encrypted disk, the lock screen's password field, one dot per character. A wrong passphrase turns the field's border and its hint red. The splash is a Plymouth theme. It runs in the initrd, so it is up from the first frame Plymouth can draw.

```nix
# configuration.nix
imports = [ strata.nixosModules.default ];
programs.strata.plymouth = {
  enable = true;
  # The system does not see your home's palette. With home-manager as a
  # NixOS module, pass yours:
  colors = config.home-manager.users.you.programs.strata.colors;
};
```

| Option (NixOS) | Default | |
|---|---|---|
| `plymouth.enable` | `false` | The splash: `boot.plymouth` with strata's theme. Off, the module sets nothing for it |
| `plymouth.colors` | Catppuccin Mocha | The base16 palette, as home-manager's `colors` |
| `plymouth.reducedMotion` | `false` | A still line and a steady cursor, as home-manager's `ui.reducedMotion` |
| `plymouth.scale` | `null` | `1`, `2` or `3`. `null` picks one from the screen's height: 2 from 1600 pixels, 3 from 2400 |
| `plymouth.quiet` | `true` | Keeps kernel, udev and systemd messages off the screen (`quiet` and log levels). Esc on the splash shows them |
| `plymouth.hideConsole` | `false` | `fbcon=vc:2-63`: no text console on tty1, so none flashes between the splash and the session. An emergency shell on tty1 can then not be seen: boot the previous generation, or use `Ctrl+Alt+F2` |

**With greetd** (as in [autologin, started locked](usage.md#logging-in)), the splash is handed straight to the session, as GDM does it. greetd deactivates Plymouth instead of waiting for it to exit, and `strata-plymouth-handoff.service` quits it once Hyprland's own frames are on every screen, so the splash stays up until Hyprland's first frame replaces it. Between that frame and the lock screen's, Hyprland draws black: started locked, it fills the screen with black, not `misc:background_color`. External monitors can also go black for a moment or two: Hyprland drives them at 8 bits per colour (10 with a `bitdepth` monitor rule), while the kernel starts them at the deepest the link allows, and a change of depth makes the monitor resync. A text console can flash on tty1 unless `hideConsole` is on. greetd also waits for every encrypted disk in `/etc/crypttab`, so no passphrase is asked for behind it. A text greeter never takes the display: the splash then stays 10 s before the console comes back, and with `hideConsole` the greeter can't be seen at all. Other display managers keep nixpkgs' own ordering.

**Limits.** The splash is laid out for the first monitor; another shows it at the same place. With several encrypted disks and no shared passphrase, a second prompt is shown as a wrong passphrase.

## Notifications

| Option | Default | |
|---|---|---|
| `notifications.mute` | `[]` | Apps whose notifications go only to the history, already read: no toast, nothing unread, critical ones included. Named as the notification centre and `strata notifications list` show them, or by desktop entry id (a portal app's id, `org.gnome.Fractal`), in any case. An app in both lists is muted |
| `notifications.noToasts` | `[]` | Apps whose notifications never toast, critical ones included: they go to the history unread |
| `notifications.silent` | `[]` | Apps whose notifications toast as usual but make no sound, even if the app asks for one. An app in this list and another gets the other's rule |

These [app rules](usage.md#notifications) cannot be changed from the notification centre or the CLI; rules set there are kept by strata-core and give way to these.

```nix
programs.strata.notifications = {
  mute = [ "Spotify" ];
  noToasts = [ "Slack" ];
  silent = [ "Steam" ];
};
```

### Sounds

| Option | Default | |
|---|---|---|
| `notifications.sound.enable` | `true` | Play a [notification sound](usage.md#sounds) when a notification toasts |
| `notifications.sound.whileLocked` | `true` | Also behind the lock screen, where nothing toasts. Says only that something arrived |
| `notifications.sound.whileSharing` | `false` | Also while a screencast runs. Off because a share often carries audio |
| `notifications.sound.themes` | `[ "ocean" "Yaru" "freedesktop" ]` | The freedesktop sound themes, in order: a sound comes from the first theme that has it. Names are the themes' directory names, in their case. `freedesktop` is always last, wherever you list it. See [the sound theme](#the-sound-theme) |
| `notifications.sound.packages` | `[ pkgs.kdePackages.ocean-sound-theme pkgs.yaru-theme ]` | Packages with the themes in `share/sounds`; sound-theme-freedesktop is always added. strata searches them by path, so the themes are found even when the systemd user manager's `XDG_DATA_DIRS` lacks your profile. Only their `share/sounds` is installed, for other apps to find. Setting it replaces the list |
| `notifications.sound.kdeTheme` | `true` | Names the generated theme to KDE apps (`[Sounds] Theme=strata` in `~/.config/kdeglobals`, merged into the file). A name already there is left alone, with a warning. Turning it off takes back only a name strata set |
| `notifications.sound.theme`, `notifications.sound.package` | `null` | Deprecated. A theme set here is put first in `themes`, a package first in `packages`, each with a warning |
| `notifications.sound.normal` | `"message-new-instant"` | The theme's sound for normal notifications; `""` for none |
| `notifications.sound.critical` | `"dialog-warning"` | For critical ones; `""` for none |
| `notifications.sound.agent` | `"message-attention"` | For an agent that needs you (a permission, a question). Ocean has it; themes without it play `message` (freedesktop, Yaru); `null` uses `normal`'s |
| `notifications.sound.longTurn` | `30` | How many seconds a hosted agent's turn must run before its end [sounds](usage.md#sounds) (`events.agentDone`, `events.agentFailed`). `0`: every turn |
| `notifications.sound.volume` | `0.4` | The starting level of strata's sounds, 0 to 1, under the system volume. The overlay's Sounds slider and `Shift`+volume keys change it while running, and strata keeps that instead from then on. The default suits Ocean, which is much louder than the freedesktop theme: raise it if you put a quieter theme first |
| `notifications.sound.disableKdeSounds` | `sound.enable` | Turns off KDE apps' own notification sounds (`[Sounds] Enable=false` in `~/.config/kdeglobals`), so strata plays them once, as for any app. Off: KDE apps play their own, and you add the ones that do to `selfSounding`. Turning it off takes back only a value strata set |
| `notifications.sound.selfSounding` | Discord (and Vesktop, Equibop, Legcord), Slack, Signal, Telegram, Element, Teams for Linux | Apps that play their own sounds: strata stays quiet for them unless one asks it for a sound. Named as for `mute`. Setting it replaces the list |
| `notifications.sound.duckMedia.enable` | `sound.enable` | Lower music and video while a strata notification sound plays, and bring them back after. See [media ducking](#media-ducking) |
| `notifications.sound.duckMedia.level` | `0.3` | The level ducked media plays at, 0 to 1 |
| `notifications.sound.duckMedia.roles` | `[ "Music" "Movie" "Game" ]` | The stream roles (`media.role`) that duck. Calls (`Communication`) never do |
| `notifications.sound.duckMedia.untaggedRole` | `"Music"` | The role given to PulseAudio apps' streams that set none (Chrome, Firefox, Electron apps), so they duck too. `null` leaves them alone |
| `notifications.sound.events.screenshot` | `{ enable = true; name = "screen-capture"; }` | The [feedback](usage.md#sounds) sound when a screenshot is taken |
| `notifications.sound.events.powerPlug` | `{ enable = true; name = "power-plug"; }` | Feedback when power is plugged in. Not when strata starts, nor for a cable changed while the machine slept |
| `notifications.sound.events.powerUnplug` | `{ enable = true; name = "power-unplug"; }` | Feedback when power is unplugged, as for `powerPlug` |
| `notifications.sound.events.batteryLow` | `{ enable = true; name = "battery-low"; }` | The low battery warning's sound. A theme without it plays `normal`'s; off, the warning makes no sound |
| `notifications.sound.events.batteryCritical` | `{ enable = true; name = "battery-caution"; }` | The critical battery warning's, falling back to `critical`'s |
| `notifications.sound.events.preview` | `{ enable = true; name = "audio-volume-change"; }` | Feedback at the new level when strata's own [sound level](usage.md#sounds) changes: at each press of the `Shift`+volume keys (a held key plays about five a second, and one more after the last press), and once after a drag of the Sounds slider |
| `notifications.sound.events.volume` | `{ enable = true; name = "audio-volume-change"; }` | Feedback when the [volume keys](usage.md#sounds) change the output's volume, so you hear the new level, and once after a drag of the overlay's volume slider. Apart from `preview`, which is for strata's own level |
| `notifications.sound.events.agentDone` | `{ enable = true; name = "complete"; }` | A hosted agent's turn of at least `longTurn` finished while you weren't in its agent window. In focus mode, only the focused project's agents |
| `notifications.sound.events.agentFailed` | `{ enable = true; name = "dialog-error"; }` | The same for a turn that failed (an error, or the agent exited mid-turn). In the freedesktop theme alone it is the same file as `critical`'s. A turn a usage limit ended toasts instead |

```nix
programs.strata.notifications.sound = {
  # Yaru first, then Ocean; freedesktop is last without being listed.
  themes = [ "Yaru" "ocean" ];
  agent = "bell";
  # Keep strata's list, and add one.
  selfSounding = options.programs.strata.notifications.sound.selfSounding.default ++ [ "zoom" ];
  events.powerUnplug.enable = false;
  events.screenshot.name = "camera-shutter";
};
```

(`options` is the module argument, as `config` is.)

#### The sound theme

GTK, dconf and KDE each take one theme name, so the order is a theme of its own. The module generates a theme named `strata` whose `index.theme` only inherits the list (`Inherits=ocean,Yaru,freedesktop`), links it at `~/.local/share/sounds/strata`, and gives that name to:

- strata itself, which follows `Inherits` and searches the theme packages by path;
- GTK 3, as `gtk-sound-theme-name`. home-manager writes GTK's `settings.ini` only with `gtk.enable`; GTK 3 on Wayland reads the dconf key;
- dconf, as `org/gnome/desktop/sound/theme-name`. Writing dconf needs the dconf service: strata's NixOS module turns on `programs.dconf.enable`; without it, turn that on yourself, or home-manager's activation fails;
- KDE apps, as `[Sounds] Theme` in `~/.config/kdeglobals` (`kdeTheme`). KNotifications reads only that file, not GTK or dconf, and uses `ocean` alone without it.

So apps that play sounds with libcanberra (GTK 3, Xfce, MATE and KDE apps) fall back through the same themes as strata. The GTK and dconf names are defaults: set your own to give those apps another theme.

With the default order Ocean supplies nearly every sound strata plays, Yaru supplies `complete` (a finished agent turn) and freedesktop supplies `screen-capture`.

To put another theme first, name it first in `themes` and add its package to `packages`:

```nix
programs.strata.notifications.sound = {
  themes = [ "Mine" "ocean" "Yaru" ];
  packages = options.programs.strata.notifications.sound.packages.default ++ [ pkgs.my-sound-theme ];
};
```

The name is the theme's directory under `share/sounds`, in its case. A theme you installed yourself, in `~/.local/share/sounds` or a directory of `XDG_DATA_DIRS`, needs no package. If the theme is quieter than Ocean, raise `volume`.

#### Media ducking

With `duckMedia.enable` (on whenever strata's sounds are), music and video drop to `level` while a strata notification sound plays and come back when it ends. WirePlumber does the ducking with its role-based linking policy. strata only sets it up and never changes another app's volume itself, so a crash cannot leave your music quiet. The setup has two parts:

- `strata-media-roles.service`, a small PipeWire client under `strata.target`, adds two sinks: "strata: media" for streams of `roles`, and "strata: notification sounds" for strata's sounds (`media.role = Notification`). Their output follows your default sink, so headphones and HDMI work as before.
- `~/.config/wireplumber/wireplumber.conf.d/50-strata-media-roles.conf` holds the level. WirePlumber reads it only when it starts, so a switch that changes it restarts WirePlumber, and every stream pauses for a moment, once.
- `~/.config/pipewire/pipewire-pulse.conf.d/50-strata-media-roles.conf` gives `untaggedRole` to PulseAudio apps' streams that set no role. pipewire-pulse reads it when it starts, and strata does not restart it, since that would disconnect every PulseAudio app. Untagged apps duck from the next login on, or right away after `systemctl --user restart pipewire-pulse`.

Things to know with it on:

- `wpctl status` and pavucontrol list the two sinks, with apps playing into them. The overlay leaves them out. The volume keys, the OSD and per-app volumes work as before.
- strata's feedback sounds (the volume keys', the screenshot shutter, the plug) never duck, so you hear the music at the level you are setting.
- `untaggedRole` tags every PulseAudio stream that sets no role. That includes a call in an Electron app, which is then ducked for the length of a sound. Native PipeWire streams are left alone, so an equaliser or other filter you set as the default sink keeps working.
- Other apps' event sounds through PulseAudio (role `event`) duck media too.
- The sinks are stereo, so 5.1 audio is downmixed. A stream you moved to a device by hand is not ducked.
- To rule it out, run `systemctl --user stop strata-media-roles`: streams go straight to the default sink at full level.

```nix
programs.strata.notifications.sound.duckMedia = {
  enable = true;
  level = 0.2;
  untaggedRole = null; # duck only apps that tag their streams (Spotify, mpv)
};
```

### Pausing on unplug

When the audio output that was playing goes away, strata pauses what was playing, so it does not carry on out loud from the speakers. That covers headphones pulled from the jack, a USB headset unplugged, a Bluetooth headset switched off or out of range, and a dock with its own audio pulled out. A "Paused" pill names the device. Players stay paused: press play to go on.

| Option | Default | |
|---|---|---|
| `media.pauseOnUnplug` | `true` | Pause every playing MPRIS player when the default output goes away. Connecting a device still switches to it (WirePlumber's choice), and pauses nothing. So do an output or port picked by hand, a Bluetooth profile switch, and PipeWire or WirePlumber restarting. Apps without MPRIS (most games) keep playing |

So that none of it plays from the speakers in the meantime, the option also adds a WirePlumber script, the unplug guard (`~/.local/share/wireplumber/scripts/strata/unplug-guard.lua`, loaded by `~/.config/wireplumber/wireplumber.conf.d/50-strata-unplug-guard.conf`). It works in two ways:

- **A sink that goes away:** WirePlumber waits 1 s before it moves that sink's streams to the next output, so they are silent while strata pauses the players. Other apps (a game, a call) are silent for that second too, then carry on on the next output. A Bluetooth profile switch (to the headset's mic for a call) makes a new sink of the same device, and that ends the wait at once. The same wait applies when the headphones of a jack whose headphones and speakers are separate outputs (SOF laptops) are pulled out.
- **Headphones pulled from a jack that shares a node with the speakers:** the speakers come on muted, and are unmuted after 1 s. The mute is never saved, so a crash cannot leave them muted.

It also turns off WirePlumber's own pause on unplug (`linking.pause-playback`). Its hold lasts only while its pause request is in flight, so a player that answers quickly is moved to the speakers with its sound still queued. strata pauses instead. A change to the option restarts WirePlumber, and streams pause for a moment, once. If the script does not load in your WirePlumber (it is written for 0.5), WirePlumber starts without it and logs why: media is still paused, just not held back.

## Power

The [Power mode and Charge limit tiles](usage.md#status-line-and-overlay) need no options: Power mode appears with power-profiles-daemon (`services.power-profiles-daemon.enable` on NixOS), and Charge limit with a battery that has `charge_control_end_threshold` and UPower 1.90 or later. Both daemons run as root and do the privileged part themselves; their polkit policies let the active session switch the profile and turn the limit on and off without a password.

The limit itself is UPower's, 80% by default. To choose another, import strata's NixOS module into the system configuration:

```nix
# configuration.nix, or the system's modules in a flake
imports = [ strata.nixosModules.default ];
programs.strata.chargeLimit = 85;
```

| Option (NixOS) | Default | |
|---|---|---|
| `chargeLimit` | `null` | The percentage the battery stops charging at while the limit is on, 20 to 100. `null` leaves UPower's own (80%). Written to UPower's hwdb (`CHARGE_LIMIT`), with a start threshold 10 below for batteries that have one; applies after a reboot, or `udevadm trigger -s power_supply` and a restart of `upower.service` |

Turning the limit on or off is not an option: the tile and the palette do it, and UPower remembers it across reboots.

Switching to Power saver at low battery is on by default at 20%: see `battery.powerSaver` under [Lock and idle](#lock-and-idle).

## Night light

The [Night light tile](usage.md#status-line-and-overlay) and its palette entry tint every screen warm, through hyprsunset, which strata runs as `strata-hyprsunset.service`. With no schedule it is a plain switch.

```nix
programs.strata.nightLight = {
  temperature = 3400;
  schedule = { from = "sunset"; to = "sunrise"; };
};
# Optional: without it, the time zone's main city. Shared with the weather,
# which fetches nothing unless programs.strata.weather.enable is on.
programs.strata.location = { latitude = 51.5; longitude = -0.1; };
```

| Option | Default | |
|---|---|---|
| `nightLight.enable` | `true` | The tile, the palette entry and hyprsunset. Off, the tile is left out. Turn it off to run `services.hyprsunset` yourself: two cannot tint at once, so having both fails evaluation |
| `nightLight.package` | `pkgs.hyprsunset` | hyprsunset 0.2 or later (its socket) |
| `nightLight.temperature` | `4000` | The tint, in kelvin, 1000 to 20000. Lower is warmer; 6500 is about neutral |
| `nightLight.schedule` | `null` | `{ from; to; }`: when it comes on and goes off by itself. Each end is `"HH:MM"` (local time), `"sunset"` or `"sunrise"`, so `{ from = "sunset"; to = "06:30"; }` works too. `null` makes it a plain switch |
| `location` | `null` | `{ latitude; longitude; }` in degrees (south and west negative), for sunset and sunrise, or `"geoclue"` to ask [GeoClue](#location) (the time zone's city until it answers); the [weather](#weather) uses it too, when turned on. `null`: the main city of the system's time zone, from tzdata's `zone1970.tab`, which in a wide zone can put them up to about an hour out. With neither (a zone such as `UTC`), a sun schedule is not used and the tile says so. Replaces `nightLight.location`, which now fails the build |

hyprsunset is started untinted and with an empty config, so profiles in `~/.config/hypr/hyprsunset.conf` are ignored: the schedule is strata's.

## Location

Apps that ask where you are (maps, weather apps, a browser) get an answer through GeoClue, once the system has it. strata's NixOS module sets it up, with strata as GeoClue's agent:

```nix
# configuration.nix, or the system's modules in a flake
imports = [ strata.nixosModules.default ];
programs.strata.geolocation.enable = true;
location = { latitude = 51.5; longitude = -0.1; };  # for source = "static"
```

| Option | Where | Default | |
|---|---|---|---|
| `geolocation.enable` | NixOS | `false` | `services.geoclue2`, with `strata` added to its whitelisted agents (nixpkgs' own kept) and its demo agent off |
| `geolocation.source` | NixOS | `"static"` | `"static"`: every app gets NixOS's `location.latitude` and `location.longitude` (needed: the build fails without them), with an accuracy of 1 km (`services.geoclue2.staticAccuracy`); nothing is sent anywhere, and GeoClue's other sources are off. `"wifi"`: GeoClue sends the Wi-Fi networks around you to [BeaconDB](https://beacondb.net) (`services.geoclue2.geoProviderUrl`) for a position, and uses modem GPS and 3G where there is hardware |
| `location` | home-manager | `null` | `"geoclue"` gives night light and the [weather](#weather) GeoClue's answer too |

**Who is asked.** A Flatpak asks through the Location portal, and strata asks you on the [permission card](usage.md#permissions); the portal remembers the answer, and "Permissions…" in the palette revokes it. GeoClue lets an unsandboxed app through without asking anyone: it cannot tell such apps apart. For them there is one switch, the overlay's Location tile (or the palette's "Turn location off", or `strata location off`), which refuses every app at once, Flatpaks included. The status line's [privacy mark](usage.md#camera-microphone-screen-and-location-in-use) shows while an app reads the location.

**Without NixOS**, enable GeoClue on the host and add `strata` to `whitelist` under `[agent]` in `/etc/geoclue/geoclue.conf`. Without that, GeoClue refuses strata's agent, and every app's request fails after 5 seconds; the Location tile says why.

## Clipboard history

Options under `programs.strata.clipboard`; see [what is never kept](usage.md#what-is-never-kept).

| Option | Default | |
|---|---|---|
| `history` | `true` | Keep a history of copies for `Mod+V`. Off: the clipboard is not watched, and the `clipboard` bind is dropped |
| `maxEntries` | `100` | The most clips kept; the oldest falls off |
| `maxTextBytes` | `262144` (256 KiB) | The largest text or file list kept; larger ones are skipped whole |
| `maxImageBytes` | `16777216` (16 MiB) | The largest image kept |
| `maxTotalBytes` | `67108864` (64 MiB) | All clips together, held in memory; the oldest fall off past it |
| `excludeClasses` | KeePassXC, 1Password, Bitwarden; [more on macOS](#macos) | Window classes, on macOS bundle identifiers (case-insensitive), whose copies are never kept |
| `excludeSources` | the LastPass, Bitwarden and 1Password Chrome extensions | Prefixes of Chromium's `chromium/x-source-url`; a copy from a matching source is never kept. Find one with `wl-paste --type chromium/x-source-url` after copying from it |

## Sharing the screen

Options under `programs.strata.sharePicker`; see [sharing the screen](usage.md#sharing-the-screen). They are written to `~/.config/hypr/xdph.conf`, which xdg-desktop-portal-hyprland reads when it starts: a change applies from the next login, or `systemctl --user restart xdg-desktop-portal-hyprland`.

| Option | Default | |
|---|---|---|
| `enable` | `true` | Pick what to share in strata's palette. Off: no `xdph.conf` is written, and xdph's own picker comes back |
| `showKeys` | `false` | An app's share pick starts with its [Keys chip](usage.md#the-keys-you-press) on |
| `rememberByDefault` | `false` | "Let the app share this again without asking" starts on (xdph's `screencopy:allow_token_by_default`) |
| `extraConfig` | `""` | More xdph settings, in its syntax, after strata's; a value set here wins. Put them here rather than writing `xdph.conf` yourself, which would collide |

## Hyprland's dialogs

`programs.strata.dialogs.enable` (default `true`) shows Hyprland's own dialogs, "Application Not Responding" and permission requests, on a strata card ([usage](usage.md#an-app-not-responding)). It puts a `hyprland-dialog` in your profile, which Hyprland finds on its `PATH` before hyprland-guiutils' (nixpkgs' Hyprland only appends that one to `PATH`). It runs `strata dialog`, and hyprland-guiutils' dialog whenever the card can't be shown. Off: Hyprland's own dialog, as without strata.

## Portals

Options under `programs.strata.portals`; see [Portals](design.md#portals). They set `xdg.portal`, write `~/.config/xdg-desktop-portal/strata-portals.conf`, and set the session's `XDG_CURRENT_DESKTOP` to `strata:Hyprland` (through Hyprland's `env`, and for the frontend's own unit in `~/.config/systemd/user/xdg-desktop-portal.service.d/strata.conf`; with Hyprland's `misc:disable_xdg_env_checks`, so it does not warn about it). The portal frontend reads its configuration when it starts: a change applies from the next login, or `systemctl --user restart xdg-desktop-portal`. Installs xdg-desktop-portal-gtk and strata's backend; xdg-desktop-portal-hyprland comes with home-manager's Hyprland module.

| Option | Default | |
|---|---|---|
| `enable` | `true` | strata's routing and backend. Off: no `strata-portals.conf`, and `XDG_CURRENT_DESKTOP` is Hyprland's own |
| `secret.enable` | on with `lock.gnomeKeyring.enable`, or with NixOS's `services.gnome.gnome-keyring.enable` | Serve the Secret portal from gnome-keyring: installs its `.portal` file and routes Secret to it. Only where gnome-keyring is the session's Secret Service |
| `routes` | `{}` | Backends per interface, merged over strata's (the table below). Keys are `org.freedesktop.impl.portal.<Name>` or `default`; values list `.portal` names in order of preference, `none` or `*`. Example: `{ "org.freedesktop.impl.portal.FileChooser" = [ "gtk" ]; }` |

Which backend serves what, with strata's routes (interfaces are `org.freedesktop.impl.portal.<Name>`; where two backends are listed, the second serves only when the first is missing):

| Interface | Backend | |
|---|---|---|
| Settings | strata, gtk | Both answer: strata the scheme, accent, contrast and reduced motion, gtk GTK's own keys (fonts, cursor) |
| Access, Notification, AppChooser, FileChooser | strata, gtk | strata's cards and palette |
| Inhibit, Screenshot, Background | strata | |
| GlobalShortcuts | strata | With Hyprland's Lua config; with hyprlang it falls to `default`, and so to hyprland |
| Wallpaper | `none` | Nothing reads what gtk's would write, so apps are told there is none |
| Secret | gnome-keyring | With `secret.enable`; otherwise nobody |
| ScreenCast, InputCapture | hyprland | By `default`. The picker for ScreenCast is strata's ([Sharing the screen](#sharing-the-screen)) |
| Print, Account, Email, DynamicLauncher, Lockdown | gtk | By `default` |
| Anything else (RemoteDesktop, Clipboard, Usb, …) | nobody | `default` is `hyprland`, `gtk`, and neither has them |

**Add no other backends.** xdg-desktop-portal-gtk and -hyprland come with strata, as above. xdg-desktop-portal-wlr serves only Screenshot and ScreenCast, which strata and hyprland already have, and the routes never pick it; xdg-desktop-portal-gnome and -kde need their own shells. One of these in home-manager's `xdg.portal.extraPortals` gets a warning, unless a route names it. A system configuration carried over from plain Hyprland that lists wlr, gtk and hyprland in `xdg.portal.extraPortals` can drop all three.

**On NixOS,** home-manager's `xdg.portal`, when home-manager is a NixOS module with `useUserPackages`, refuses to evaluate unless the system links `/share/xdg-desktop-portal` and `/share/applications`. strata's NixOS module (`imports = [ strata.nixosModules.default ];`, as under [Power](#power)) does that by turning on NixOS's `xdg.portal.enable`, with xdg-desktop-portal-gtk and the same `default` route as a config package (in the system profile's `share/xdg-desktop-portal`, which the frontend reads last). It writes nothing to `/etc/xdg/xdg-desktop-portal`, so routes the system keeps there (`xdg.portal.config`) still apply to what the home's file leaves unserved. `programs.hyprland.enable` sets the same and adds xdg-desktop-portal-hyprland; the two go together. Nothing else is needed of the system.

| Option (NixOS) | Default | |
|---|---|---|
| `portals.enable` | `true` | Sets `xdg.portal.enable` (as a default) and adds xdg-desktop-portal-gtk to `xdg.portal.extraPortals`. Off: link the two paths yourself (`environment.pathsToLink`), or leave it to `programs.hyprland.enable` |

## App permissions

`programs.strata.permissions` gives apps explicit answers for the portals' permission tables, so a new machine needs no clicking. Each kind is an attribute set of app id to a bool: `true` allows, `false` denies.

```nix
programs.strata.permissions = {
  camera."com.example.App" = false;
  notifications."org.signal.Signal" = true;
  tiles."org.syncthing.Syncthing/sync" = true;
  commands."org.example.Backup" = true;
};
```

| Kind | Key | Table | Id |
|---|---|---|---|
| `tiles` | `<app-id>/<tile-id>` | `strata-tiles` | the key |
| `commands` | `<app-id>` | `strata-commands` | the key |
| `attention` | `<app-id>` | `strata-attention` | `urgent` |
| `projects` | `<app-id>` | `strata-projects` | `projects` |
| `share` | `<app-id>` | `strata-share` | `share` |
| `camera` | `<app-id>` | `devices` | `camera` |
| `microphone` | `<app-id>` | `devices` | `microphone` |
| `speakers` | `<app-id>` | `devices` | `speakers` |
| `screenshot` | `<app-id>` | `screenshot` | `screenshot` |
| `background` | `<app-id>` | `background` | `background` |
| `wallpaper` | `<app-id>` | `wallpaper` | `wallpaper` |
| `notifications` | `<app-id>` | `notifications` | `notification` |
| `gamemode` | `<app-id>` | `gamemode` | `gamemode` |
| `realtime` | `<app-id>` | `realtime` | `realtime` |

- **The portals' kinds are written to the permission store** when strata-core starts, where xdg-desktop-portal reads them. When something else changes or deletes one (the portal's own dialog, `flatpak permission-set`, `flatpak permission-reset`), strata-core writes it back. Change a value in Nix and the next start rewrites it.
- **An entry you drop from Nix is deleted at the next start**, unless the store's value is no longer the one strata wrote: then someone changed it since, so it is left alone. strata-core keeps what it wrote in `$XDG_STATE_HOME/strata/nix-permissions.json` (`~/.local/state/strata/nix-permissions.json`). An entry that already had the right value when strata first looked is not recorded, so dropping it leaves your answer in place.
- **`tiles`, `commands`, `attention`, `projects` and `share` are held in memory and never written to the store.** `true` approves an [external tile](external-tiles.md) without placing it. `false` denies it, even when `overlay.tiles` or `overlay.sliders` names it. For `commands`, `true` shows an app's [palette commands](external-commands.md) without the card, and `false` denies them. For `attention`, `true` lets an app's urgent [badge](external-badges.md) pulse without the card, and `false` denies it (its count still shows). For `projects`, `true` gives an app the [Projects1](external-projects.md) grant without the card, and `false` denies it. The grant covers everything the card lists, including what later versions add under it (bringing a project to the front on your click, placing the app's own windows, adding chooser folders, and opening a terminal for an app outside a sandbox). For `share`, `true` lists an app's [share targets](external-share.md) in a capture's Send to… without the card, and `false` denies them.
- **An app that asks for several at once** ([External permissions](external-permissions.md)) sees a `projects`, `attention`, `commands`, `share`, `camera`, `screenshot` or `tiles` answer from Nix (a placed tile's too) on the card as "Set in Nix" (`true`) or not at all (`false`). The card never stores either. For `camera` and `screenshot` that is where the portal can [identify the app](external-permissions.md#the-portals-permissions).
- **The palette's Permissions mode lists them as "set in Nix".** Tab and Shift+Delete do nothing for them.
- **A key is an app id** (A-Z, a-z, 0-9, `_`, `.` and `-`, at most 255 characters). The empty id, which the store uses for every app outside a sandbox that the portal cannot identify, is refused: Nix does not answer for all of those at once. A tile's key adds `/<tile-id>` (a-z, 0-9 and `-`, at most 32).
- **For an app outside a sandbox, a portal's key works only if it is the id the portal finds** ([how](permissions.md#how-an-app-gets-its-id)), which may not be the one you expect: Spotify, built on Chromium, has none. `strata permissions whoami <pid|window>` shows it for a running app ([more](permissions.md#which-id-an-app-has)). And a `false` holds only while the app asks ([What a "no" is worth](permissions.md#what-a-no-is-worth)).
- **Some answers do nothing.** No portal reads `microphone` or `speakers`, and strata offers apps no wallpaper portal, so `wallpaper` counts only if you route `org.freedesktop.impl.portal.Wallpaper` in `portals.routes`. Setting one of these warns when the configuration is evaluated. `background` is read for Flatpaks and Snaps only.
- **Left out:** `location` and `inhibit` hold an accuracy and kinds, not yes or no. `usb` and the restore tokens (`screencast`, `remote-desktop`, `input-capture`) are not answers to set ahead.

## Electron and Chromium apps

Electron and Chromium apps run under XWayland unless told otherwise, and come out blurry at a fractional scale. strata tells them to use Wayland, in two halves:

| Option | Module | Default | |
|---|---|---|---|
| `ozoneWayland.enable` | home-manager | `true` | Sets `ELECTRON_OZONE_PLATFORM_HINT=auto`, which Electron 28 to 37 read (later ones pick Wayland themselves): through Hyprland's `env`, for what Hyprland starts, and in systemd's user environment (`systemd.user.sessionVariables`, as a default), for what strata starts. A value of your own in `systemd.user.sessionVariables` is used for both |
| `ozoneWayland.enable` | NixOS | `true` | Sets `NIXOS_OZONE_WL=1` (`environment.sessionVariables`, as a default), which nixpkgs' Electron and Chromium wrappers read. Needs strata's NixOS module (`strata.nixosModules.default`) in the system configuration |

Both apply from the next login. A flag for one app (`commandLineArgs`) and the GPU's video drivers stay yours.

## Polkit

Options under `programs.strata.polkit`; see [Authentication required](usage.md#authentication-required). strata-core registers as the session's polkit authentication agent, so a request for a password (pkexec, a privileged D-Bus action) is strata's card.

| Option | Default | |
|---|---|---|
| `enable` | `true` | Register strata's agent. Off: strata-core leaves polkit alone |
| `maxFailures` | `3` | Failed attempts before strata gives up on a request and polkit refuses it |

polkit keeps **one agent per session**. Turn any other one off, or strata-core leaves the session to it: it logs `another authentication agent (…) is registered` and shows no card. With home-manager's `services.hyprpolkitagent.enable` on, the configuration does not evaluate until one of the two is off. Other agents usually start from Hyprland's `exec-once` (`polkit-gnome-authentication-agent-1`, `lxpolkit`, `polkit-kde-authentication-agent-1`) or a user unit (`systemctl --user disable --now hyprpolkitagent`). After turning one off, restart strata-core (`systemctl --user restart strata-core`), which registers once at start.

polkit itself is the system's. strata's NixOS module turns it on (`programs.strata.polkit.enable`, on by default, sets `security.polkit.enable` as a default). The password is checked by polkit's helper: with polkit 126 and later it runs as root from `polkit-agent-helper.socket` (on with polkit on NixOS); with older polkit, strata runs the setuid `polkit-agent-helper-1` (`/run/wrappers/bin`, `/usr/lib/polkit-1`, `/usr/libexec`). Either way it runs the `polkit-1` PAM stack, so whatever that stack asks for (a fingerprint, a security key) works as with polkit's own agents.

## Network secrets

Options under `programs.strata.networkSecrets`; see [Joining a Wi-Fi network](usage.md#joining-a-wi-fi-network). strata-core registers as a NetworkManager secret agent, so the passwords NetworkManager needs are asked for in the palette.

| Option | Default | |
|---|---|---|
| `enable` | `true` | Register strata's agent. Off: a network or VPN that needs a password fails unless another agent (nm-applet, say) answers; open networks still join from the palette |

NetworkManager keeps **several agents** per user and asks them in turn, so another one (nm-applet, GNOME Shell's) can stay. NetworkManager itself is the system's (`networking.networkmanager.enable` on NixOS); without it, strata-core waits and registers when it starts. VPN plugins are found by their `.name` files in `/etc/NetworkManager/VPN` (where NixOS links them) and `/usr/lib/NetworkManager/VPN`; a plugin whose auth dialog supports `--external-ui-mode` says what to ask for, and any other gets a single password field.

## Bluetooth pairing

Options under `programs.strata.bluetooth`; see [Pairing a Bluetooth device](usage.md#pairing-a-bluetooth-device). strata-core registers as BlueZ's pairing agent, so the palette can pair a new device and the code to confirm is strata's card.

| Option | Default | |
|---|---|---|
| `enable` | `true` | Register strata's agent. Off: strata-core leaves BlueZ's agents alone, and the palette offers no pairing |

BlueZ keeps **one default agent**. With home-manager's `services.blueman-applet.enable` on, the configuration does not evaluate until one of the two is off. Another agent started some other way, and registered after strata-core, takes the default; strata's own pairings still work, but requests strata did not start go to that agent. Bluetooth itself is the system's (`hardware.bluetooth.enable` on NixOS). Without bluetoothd, strata-core waits and registers when it starts.

## Firmware updates

Options under `programs.strata.firmware`; see [Firmware updates](usage.md#firmware-updates). strata-core asks fwupd for updates and sends one low-urgency notification per new release.

| Option | Default | |
|---|---|---|
| `enable` | `true` | Announce firmware updates. Off: strata-core never asks fwupd |
| `securityOnly` | `false` | Announce only releases that fwupd lists security issues for (CVE or vendor advisory ids). Most BIOS releases list none, so this is off by default |

fwupd is the system's. strata's NixOS module turns it on, with its metadata refresh timer:

```nix
# configuration.nix, or the system's modules in a flake
imports = [ strata.nixosModules.default ];
# On by default; false leaves services.fwupd to the host.
programs.strata.firmware.enable = true;
```

| Option (NixOS) | Default | |
|---|---|---|
| `firmware.enable` | `true` | Turn on `services.fwupd` (as a default, so a host's own `services.fwupd.enable = false` wins). fwupd's module turns polkit on as well |

Without fwupd, or with its daemon not answering, strata-core says so once in its log and announces nothing.

## NixOS updates

strata doesn't check for NixOS updates itself. [nixos-update-manager](https://calebstew.art/nixos-update-manager/) does: a home-manager daemon, a project of its own, that checks, builds and applies your flake's updates, and shows as one tile in the [overlay](#overlay). strata neither installs it nor depends on it, and has no options for it. See [NixOS updates](../site/features/updates.md) for how it looks.

It needs standalone home-manager and a git checkout of your configuration that declares `nixosConfigurations.<host>` and `homeConfigurations."<user>@<host>"`. Its [installation page](https://calebstew.art/nixos-update-manager/installation/) has the flake input. With it added:

```nix
# the home-manager configuration, beside strata.homeModules.default
imports = [ nixos-update-manager.homeModules.default ];

services.nixos-update-manager = {
  enable = true;
  flakePath = "/home/alice/nixos";   # the checkout it updates
  frontend = "strata";               # the overlay tile, not a tray icon
};

# Place the tile and approve it without asking: the default list, with
# the tile second. A list replaces the default, so keep the rest.
programs.strata.overlay.tiles = [
  "network"
  "external:art.calebstew.NixOSUpdateManager/updates"
  "bluetooth"
  "keep-awake"
  "timers"
  "spend"
  "power-mode"
  "charge-limit"
  "night-light"
  "location"
  "external"
];
```

Name the tile. Without that, the overlay asks once whether to allow it, and then `external`, at the end of the default list, shows it. But the shade shows at most 8 tiles, so on a laptop with every device the tiles before it fill the shade and the tile never shows. An apply asks for your password through polkit, which strata's [polkit agent](#polkit) answers. For a prompt that names the system being activated, import its NixOS module too (`nixos-update-manager.nixosModules.default`, with `services.nixos-update-manager.enable = true`). Don't also turn on `system.autoUpgrade`: both would switch the system.

## Removable drives

Options under `programs.strata.drives`; see [Removable drives](usage.md#removable-drives). strata-core follows udisks and sends a notification when a drive is plugged in. Nothing is mounted until you ask.

| Option | Default | |
|---|---|---|
| `enable` | `true` | Follow removable drives. Off: strata-core never asks udisks, and the palette and the shade list no drives |

udisks is the system's. strata's NixOS module turns it on:

```nix
# configuration.nix, or the system's modules in a flake
imports = [ strata.nixosModules.default ];
# On by default; false leaves services.udisks2 to the host.
programs.strata.drives.enable = true;
```

| Option (NixOS) | Default | |
|---|---|---|
| `drives.enable` | `true` | Turn on `services.udisks2` (as a default). udisks' module turns polkit on as well. fwupd's module (`firmware.enable`) turns udisks on by itself, so a host's own `services.udisks2.enable = false` needs `firmware.enable = false` too |

Without udisks, strata-core says so once in its log and lists no drives.

## Agents

Everything here but `agents.spend.weeklyAlertUsd` defaults to on when `programs.claude-code.enable` is set.

| Option | Default | |
|---|---|---|
| `agents.claudeCode.enable` | `programs.claude-code.enable` | Add strata's hooks to Claude Code's settings, next to yours |
| `agents.claudeCode.events` | every event strata reads | Trim it for a Claude Code that warns about an unknown hook event |
| `agents.claudeCode.hooks` | (read-only) | The generated hooks, for writing a settings file yourself |
| `agents.host.enable` | `programs.claude-code.enable` | `strata-sidecar.service`, which runs [hosted agents](agents.md#hosted-agents) |
| `agents.host.claude` | `programs.claude-code.package`'s `claude` | The `claude` the host runs and a hand-off resumes. `null` lets the Agent SDK find one on `PATH` |
| `agents.host.memory.max`, `.total.max` | `"50%"`, `"75%"` | [Memory limits](agents.md#memory-limits) for each hosted agent and for all of them; also `.high`, `.swapMax`, and `.enable` |
| `agents.design.enable` | `agents.host.enable` | The [design mode](agents.md#design-mode) viewer |
| `agents.design.approve.pullRequest` | `null` | Whether a design's Approve asks the agent to open a pull request after implementing it. `null`: on for projects whose `origin` is on GitHub. A project's own setting wins (`strata project approve`, the palette) |
| `agents.design.approve.codeReview` | `null` | Whether it asks for code review once done; `null` as above |
| `agents.design.approve.message` | `null` | The whole message Approve sends, in place of the one built from the two above |
| `agents.keepAwake.enable` | `programs.claude-code.enable` | Hold off suspend (not the lock or the screens) while an agent session is working: a turn, or a hosted session's background task. Waiting on you does not count. [More](usage.md#lock-and-idle) |
| `agents.keepAwake.maxHours` | `4` | The longest one session holds suspend off in a row, until you next prompt or answer it. `null`: no limit |
| `agents.spend.weeklyAlertUsd` | `null` | A notification when the week's estimated [spend](agents.md#spend) passes this many US dollars. `null` turns it off |
| `agents.remote.enable` | `false` | `strata-remote.service`, the bridge for [remote access](agents.md#remote-access). Set it up from strata: the token goes in the login keyring, not in Nix |

Enabling `programs.claude-code` gives `~/.claude/settings.json` to home-manager. By default the file becomes a read-only link, so settings Claude Code writes itself (`/config`, `/model`) no longer stick. `programs.claude-code.mutableSettings = true` merges the declared settings into a writable file instead. Without the home-manager module, see [agents.md](agents.md#terminal-agents) for the hook snippet.

## macOS

strata's macOS version ([#601](https://github.com/calebstewart/strata/issues/601)) uses the same module, `homeModules.default`. Of the options above it reads `enable`, `package`, `modifier`, `keymap.enable`, `binds`, `terminal.package`, `sidecarPackage`, `appPackage`, `colors`, `clipboard`, `spaces` ([below](#spaces-on-macos)), `overlay.holdDelay`, `agents.host.enable`, `agents.host.claude` and `agents.keepAwake`. The rest do nothing there. It also has its own:

| Option | Default | |
|---|---|---|
| `aerospace.enable` | `true` | Run AeroSpace at login, with strata's settings and binds in `programs.aerospace.settings`. Your own settings and keys win. Off, AeroSpace is yours to run and configure, and strata's keys are not bound |
| `aerospace.package` | `programs.aerospace.package` | The `aerospace` command the daemon runs |
| `binds.<name>.aerospace` | | The AeroSpace command, for a bind of your own. `key` is spelled as AeroSpace does (`tab`, `leftSquareBracket`) |
| `binds.<name>.app` | | What the key shows or hides in Strata.app (`"palette"`, `"clipboard"`, `"agents"`, `"inbox"`, `"conversations"`, or `"overlay"` while it is held), instead of an AeroSpace command |
| `macos.app.enable` | `true` | Run Strata.app, which draws the palette, the agent windows and their inbox, the status line, the overlay and the cards of timers that rang, and keeps the clipboard's history |
| `macos.statusLine.enable` | `true` | Draw the status line. AeroSpace's `gaps.outer.top` is then 3, unless you set it: anything less puts windows under the line |
| `macos.hideMenuBar` | `true` | Hide macOS's menu bar completely |
| `macos.hideDock` | `true` | Have the Dock hide until the pointer reaches its edge. Applies from the next login, or after `killall Dock` |
| `macos.terminalCommand` | from `terminal.package` | Opens a project's first terminal; `{dir}` is its directory. `null`, the default for Ghostty, asks the running Ghostty for a window, and macOS asks once whether strata may control it |

The keys, each a bind of the name given. `keymap.enable = false` drops them all.

| Keys | | Binds |
|---|---|---|
| `Mod+Space`, `Mod+V` | The palette, the clipboard's history | `palette`, `clipboard` |
| hold ``Mod+` `` | The [overlay](#the-overlay-on-macos) | `overlay` |
| `Mod+H` `J` `K` `L` | Focus the window that way, on the next monitor at the edge | `focus-left`, `-down`, `-up`, `-right` |
| `Mod+Shift+H` `J` `K` `L` | Move the window that way | `move-column-left`, `move-window-down`, `move-window-up`, `move-column-right` |
| `Mod+Tab`, `Mod+Shift+Tab` | The project this monitor showed before; send the window there and follow it | `previous-project`, `move-to-previous-project` |
| `Mod+C`, `Mod+R` | Comms, research; again goes back to the project | `comms`, `research` |
| `Mod+O`, `Mod+Shift+O` | Send the project, or the window, to the next monitor | `move-project-to-monitor`, `move-window-to-monitor` |
| `Mod+Enter` | A terminal in the project's directory | `terminal` |
| `Mod+Q`, `Mod+Shift+F`, `Mod+Shift+Space` | Close, fill the monitor, float | `close-window`, `fullscreen`, `toggle-floating` |
| `Mod+-`, `Mod+=` | Narrower, wider (shorter, taller when stacked) | `column-narrower`, `column-wider` |
| `Mod+/`, `Mod+,` | Tiles, or an accordion; again turns it the other way | `layout-tiles`, `layout-accordion` |
| `Mod+Shift+R`, `P`, `W` | Copy a picture of a region, the screen, a window | `screenshot-region`, `-screen`, `-window` |
| `Mod+Shift+;` | Service mode: `R` flattens the layout, `F` floats, `Backspace` closes all other windows, `Esc` reads the config again | `service-mode` |

strata's other settings for AeroSpace: one workspace for Home on each monitor, 1 on the main one and 2 on the second; no gaps but the status line's; the mouse follows the focus to another monitor; and an app hidden with `Cmd+H` comes back. It also has macOS keep separate spaces for each monitor, which applies from the next login, and turns off showing the desktop at a click on it.

### Spaces on macOS

The [spaces](#spaces) are AeroSpace workspaces that belong to no project. One takes the place of the project on the focused monitor. Its key again, or `Mod+Tab`, goes back to the project; `Esc` does not, as AeroSpace cannot pass a key on to the app. A space the other monitor shows is focused there.

Apps are named by bundle identifier (`osascript -e 'id of app "Slack"'`):

```nix
programs.strata.spaces.comms.apps = {
  slack.appId = "com.tinyspeck.slackmacgap";
  signal.appId = "org.whispersystems.signal-desktop";
};
```

- **Every window of a space's app goes to the space**, wherever it was opened. So a link opened from a project takes you to research.
- **Comms** starts with no apps. Those you name open in the background at login, unless their `autostart` is off, and with the key when they have no window.
- **Research** is Google Chrome as it is, with your own profiles, opened with the key. For another browser, set `spaces.research.apps.browser.appId`. `research.package`, `dataDir`, `extraArgs` and `autostart` do nothing here.
- **Media** and your own work the same way. `media.apps.spotify` is Spotify's own app.
- **`classes`** are bundle identifiers too, of apps whose windows go to the space but which it does not open.

Your own `on-window-detected` callbacks come first, and AeroSpace runs only the first that matches a window.

### Strata.app

Strata.app runs as the launchd agent `strata-app`, which logs to `~/Library/Logs/strata-app.log`. It holds its keys itself, so a key it shares with the main mode of your own AeroSpace settings is an error, and one another app holds (Raycast's is `Option+Space` until changed) may not reach it.

The palette searches projects, windows, apps and power actions, ranked as on Linux by match and by what you pick often. `Enter` opens the selected one, `↓` `↑`, `Ctrl+N` `Ctrl+P` or `Ctrl+J` `Ctrl+K` move, and `Esc` or a click outside closes. An absolute path (`/…` or `~/…`) opens as a project. Apps come from `/Applications`, `~/Applications`, `/System/Applications`, `/System/Library/CoreServices/Applications` and the folders directly in them, and the Finder; one that is running comes to the front instead of starting again. Without the daemon, only apps and actions that do not need it are listed.

Agents are in it as on Linux: "Go to" each session, with its project and state, "New agent in" each project (type the prompt, `Tab` for the branch's name), "Project intake in" each project, "Reopen" for each closed session, and ["Search conversations…"](usage.md#searching-conversations). Designs and handing off are not there yet. To give the search a key, set a bind's `app` to `conversations`.

The power actions are Lock, Sleep, Restart, Shut down and Log out, with showing or hiding the menu bar beside them. Until something is typed they come last, however often you use them, so that `Enter` alone never locks the Mac. Restart, Shut down and Log out take a second `Enter`; typing or moving takes the first one back. macOS then asks every app to quit, and one with unsaved work can call it off. The first time, macOS asks whether Strata may control loginwindow. If the palette closed meanwhile, allowing it starts nothing: choose the action again. It may ask again after an update of strata, as it knows the app only by its exact build. If you refused, allow it under System Settings › Privacy & Security › Automation.

**Keep awake** is in the palette as on Linux ("Keep awake", "Keep awake for 1 hour", "Stop keeping awake") and in `strata awake`. While it is on, neither the Mac nor its screens sleep for want of input. Behind the lock the screens go off as usual and the Mac stays up. It outlasts a restart of the daemon, not a log out. With `agents.keepAwake.enable`, whose default here is `agents.host.enable`, an agent session that works keeps the Mac up but not the screens, by [Linux's rules](usage.md#lock-and-idle). The palette names the sessions. `pmset -g assertions` shows both, under `strata-core-macos`. Closing the lid and choosing Sleep still put the Mac to sleep.

[Timers and alarms](usage.md#timers-and-alarms) are typed into the palette as on Linux: `timer 10m tea`, `alarm 7:30`. One that rings shows a card in the top right corner of the focused monitor, with a sound, until you snooze or dismiss it. It is Strata's own card, not a macOS notification, so macOS's focus modes do not hold it back and it shows while you share the screen. A restart of the daemon drops the cards still open.

`Mod+V` shows the [clipboard's history](usage.md#clipboard-history): what was copied since the Mac was last unlocked, in memory only. `Enter` puts a clip back on the clipboard, `Shift+Delete` forgets it, and `Esc` closes or goes back to the search. What is never kept differs a little from Linux:

- Copies marked as secret, transient or generated the way [nspasteboard.org](https://nspasteboard.org) describes, as password managers do.
- Copies made while a password manager is in front. `clipboard.excludeClasses` takes bundle identifiers here; the default has Passwords, Keychain Access, 1Password, Bitwarden, LastPass and KeePassXC.
- Copies that Chromium says are from one of `clipboard.excludeSources`.
- Copies from your iPhone or iPad (Universal Clipboard): which app they are from is not known.

macOS can ask before an app reads what another one copied, the first time right after you copy something. If you refuse, or it asks every time, nothing is kept and the palette says so: allow Strata under System Settings › Privacy & Security › Paste from Other Apps.

The status line is 3px along the top of every monitor, or directly above the windows on a display with a camera housing (a notch):

- **Projects**: one part per open project in its own colour, bright for the one this monitor shows and dim for the rest. Home is grey and comes last. A click shows the project on that monitor, or goes to the monitor that shows it already. Clicks do nothing while the menu bar shows.
- **Cyan**: an agent finished, and you have not reviewed its work yet.
- **Red**: an agent failed.
- **Pulsing mauve**: an agent needs you. It is steady with macOS's Reduce Motion on.

It is empty while the daemon is not running, and gone on a monitor that shows an app in macOS's full screen. It has no battery or camera segment as on Linux.

**Beside the notch**, where macOS puts no windows, the strip above the line is black, with the project this display shows on the left and the date and time on the right.

**Hover** the line, or that strip, for a moment to see the names of its parts: each project with its number of windows, and how many agents are to review, failed or need you. Click a project to show it. In the strip the names fade in where the project and the time were, on both sides of the notch and never under it. On other displays they slide down over the top of the windows, as on Linux, and leave when the pointer does. Where names have little room, the number of windows goes first.

While the menu bar shows, there is no strip and nothing to hover: the line is just under the menu bar on a display with a notch.

With `macos.hideMenuBar`, Strata turns on macOS's own "automatically hide the menu bar" and makes the bar transparent, so that the pointer at the top edge does not show it. The status line and the strip beside a notch take the clicks there. The menus still open from the keyboard (`Ctrl+F2`), and "Show or hide the menu bar" in the palette brings the bar back until Strata next starts. The transparency is a private macOS call: if an update of macOS breaks it, the bar shows when the pointer reaches the top. Auto-hide stays on when you turn the option off or remove Strata: turn it off under System Settings › Menu Bar.

Not there: apps' own actions ("Firefox: New Private Window"), which macOS apps do not declare; and the names of the apps that hold off a restart or sleep, on the power actions or on keep awake. Sleep does not wait for them.

`agents.host.enable` runs the agent host as the launchd agent `strata-sidecar`, which logs to `~/Library/Logs/strata-sidecar.log`. See [Agents](agents.md#on-macos) for what hosted agents lack there. The daemon and the agent host start through a login `zsh`, so agents have the `PATH` your terminal has. If Claude Code is not installed by `programs.claude-code`, only `agents.host.enable = true` is needed as long as `claude` is on that `PATH`.

### The overlay on macOS

Hold ``Option+` `` and a shade comes down on the focused monitor, over full-screen apps too. Let go of either key and it leaves. It never takes the keyboard.

- **Along the top**, the status line with its names, as when you hover it: beside the notch on a display that has one. A click on a project shows it.
- **The clock and date.**
- **Keep awake.** A click turns it on, until turned off, or off. It reads **Held** while an agent that works keeps the Mac up.
- **Timer**, while one runs: the soonest.
- **Spend**: what agents spent this week and each project's share, or the 5-hour and weekly [usage limits](agents.md#usage-limits) once an agent has reported them.
- **Battery**, on a Mac that has one.
- **Agents**, those that need you first. A click opens the session, or the project of an agent in a terminal.

It also leaves when you go to another app, project or monitor, open one of Strata's other surfaces, when the screen locks or sleeps, and after 20 seconds without a click. It then stays away until the key is released.

If it never shows, another app may hold the key for itself, which macOS does not tell Strata: give one of them another key. If it closes too early or stays too long, `~/Library/Logs/strata-app.log` has a line for each time it closed, with the reason.

The key is a bind like the others. macOS tells an app about a modifier held alone only with the Input Monitoring permission, so `overlay.key` does nothing here. To hold a single key, use one that types nothing, or map a spare key to it with Karabiner:

```nix
programs.strata.binds.overlay = {
  key = "f13";
  mods = [ ];
};
programs.strata.overlay.holdDelay = 200;  # milliseconds; 0, the default, shows it at once
```

With the default key, the US keyboard's ``Option+` `` no longer types a grave accent: hold the letter instead, or change the key.

Linux's other tiles are not there: Control Centre has Wi-Fi, Bluetooth, sound and brightness.

## Packages

`package` (daemon and CLI), `shellPackage`, `lock.package`, `sidecarPackage` and `quickshellPackage` default to the flake's own builds. Override them only to patch strata.
