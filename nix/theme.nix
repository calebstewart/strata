# strata's design system: colour roles derived from a base16 palette, plus
# the design tokens (type, spacing, radii, surfaces, motion, formats).
#
# Every strata surface (Quickshell, Hyprland, the daemon) draws from these
# roles rather than from base16 slots directly, so the meaning of a colour
# lives in one place. The accents follow the design: blue (base0D) is the
# accent, cyan (base0C) means unread notifications, mauve (base0E) means an
# agent needs you.
#
# QML reads all of it through the generated Theme singleton (mkThemeQml),
# which documents the token names.
#
# Pure: takes a nixpkgs `lib`, returns functions. Colours are six hex digits
# with no "#", as in a base16 (nix-colors) palette.
{ lib }:
rec {
  # base00 .. base0F, in order.
  slots = map (i: "base0${lib.toHexString i}") (lib.range 0 15);

  # Catppuccin Mocha, so a standalone install looks finished. Consumers with a
  # palette of their own (nix-colors' config.colorScheme.palette) pass it in.
  defaultPalette = {
    base00 = "1e1e2e";
    base01 = "181825";
    base02 = "313244";
    base03 = "45475a";
    base04 = "585b70";
    base05 = "cdd6f4";
    base06 = "f5e0dc";
    base07 = "b4befe";
    base08 = "f38ba8";
    base09 = "fab387";
    base0A = "f9e2af";
    base0B = "a6e3a1";
    base0C = "94e2d5";
    base0D = "89b4fa";
    base0E = "cba6f7";
    base0F = "f2cdcd";
  };

  missingSlots = palette: lib.filter (slot: !(palette ? ${slot})) slots;

  # A colour's brightness for comparing two colours: Rec. 709's weights on
  # the encoded channels, in integers. Not a luminance (the channels are not
  # linearised), which an ordering between two distant colours does not need.
  brightness =
    hex:
    let
      channel = i: lib.fromHexString (builtins.substring (2 * i) 2 hex);
    in
    2126 * channel 0 + 7152 * channel 1 + 722 * channel 2;

  # "light" when the background (base00) is brighter than the text (base05),
  # else "dark": what the Settings portal tells apps (#287). No threshold, so
  # any palette whose text is darker than its background is a light one.
  scheme = palette: if brightness palette.base00 > brightness palette.base05 then "light" else "dark";

  # `fg` and `bg` mixed, `num/den` of the way from `bg` to `fg`, channel by
  # channel. Works for light palettes too (fg darker than bg).
  mix =
    num: den: fg: bg:
    let
      channel =
        i:
        let
          f = lib.fromHexString (builtins.substring (2 * i) 2 fg);
          b = lib.fromHexString (builtins.substring (2 * i) 2 bg);
          d = (f - b) * num * 2;
          # Rounded to the nearest integer, halves away from zero.
          v = b + (d + (if d < 0 then -den else den)) / (2 * den);
          hex = lib.toLower (lib.toHexString v);
        in
        if v < 16 then "0${hex}" else hex;
    in
    lib.concatMapStrings channel [
      0
      1
      2
    ];

  roles = palette: rec {
    background = palette.base00;
    surface = palette.base01;
    surfaceHigh = palette.base02;
    muted = palette.base03;
    subtle = palette.base04;
    foreground = palette.base05;

    # Secondary and tertiary text: 7/9 and 5/9 of the way from background to
    # foreground. base04 (`subtle`) is too faint to read as text. With the
    # default palette these are Catppuccin's own subtext0 and overlay1.
    text2 = mix 7 9 palette.base05 palette.base00;
    text3 = mix 5 9 palette.base05 palette.base00;

    accent = palette.base0D;
    notify = palette.base0C;
    attention = palette.base0E;

    ok = palette.base0B;
    warn = palette.base0A;
    error = palette.base08;

    # Code coloured by syntax (strata-core's span roles), from base16's usual
    # syntax slots so a palette's own code colours apply. Comments are text3
    # (drawn italic): base03 is too faint to read as text. A diff's roles
    # reuse ok, error, accent and text3 (shell/agents/syntax.js).
    syntaxKeyword = palette.base0E;
    syntaxType = palette.base0A;
    syntaxFunction = palette.base0D;
    syntaxString = palette.base0B;
    syntaxConstant = palette.base09;
    syntaxMeta = palette.base0C;
    syntaxComment = text3;
  };

  # Project colours (#35), in the order strata-core hands out their indices
  # (a project's `color`). First the hues no signal uses: blue, peach, green,
  # flamingo, lavender. Then a deep variant of each, 7/20 of the way to the
  # background, and a pale one, 2/5 of the way to the foreground. Deep comes
  # first: base16 palettes are often pastel (Catppuccin is), and there the
  # pale variants sit too close to their base hue and to each other (Mocha's
  # lavender and pale blue are about 2.5 apart in OKLab, x100) to tell apart
  # on a 3px line. With up to 10 projects open, no pale colour is used. Never cyan (unread), mauve (agent), yellow or red (battery; red is also capture in use, #288).
  # QML wraps an index past the end back to the start.
  projectHues = [
    "base0D"
    "base09"
    "base0B"
    "base0F"
    "base07"
  ];
  projectColours =
    palette:
    let
      hues = map (slot: palette.${slot}) projectHues;
    in
    hues ++ map (c: mix 13 20 c palette.base00) hues ++ map (c: mix 3 5 c palette.base05) hues;

  # The font families the UI is set in. The home-manager module passes its
  # `programs.strata.fonts.*.family` options here, and installs the fonts.
  defaultFonts = {
    sans = "Inter";
    mono = "JetBrains Mono";
  };

  # strata's design tokens (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase2/design-system.html), in
  # unscaled pixels and milliseconds. mkThemeQml turns them into the Theme
  # singleton; they are here, not only in QML, so anything else drawing
  # strata's surfaces (Hyprland's blur in #34, say) reads the same numbers.
  tokens = {
    # Type scale. `font` names a defaultFonts family; `tracking` is letter
    # spacing in em, as CSS writes it.
    type = {
      display = {
        font = "sans";
        size = 64;
        weight = 200;
        tracking = -0.04;
      };
      # The lock screen's clock: display's weight at about 7x body.
      lockClock = {
        font = "sans";
        size = 96;
        weight = 200;
        tracking = -0.05;
      };
      title = {
        font = "sans";
        size = 18;
        weight = 600;
      };
      body = {
        font = "sans";
        size = 14;
        weight = 400;
      };
      label = {
        font = "sans";
        size = 13;
        weight = 500;
      };
      hint = {
        font = "mono";
        size = 12;
        weight = 400;
      };
      eyebrow = {
        font = "mono";
        size = 11;
        weight = 600;
        tracking = 0.12;
        uppercase = true;
      };
      # The scratch panel's terminal (shell/scratch/ScratchPanel.qml).
      terminal = {
        font = "mono";
        size = 13;
        weight = 400;
      };
    };

    space = {
      xs = 4;
      s = 8;
      m = 12;
      l = 16;
      xl = 24;
      xxl = 32;
    };

    radius = {
      chip = 4;
      row = 8;
      card = 12;
      panel = 16;
      # The palette box, a touch tighter than a panel.
      palette = 14;
    };

    # Component sizes more than one surface shares: a list row, a text field
    # or control, a status dot, the toast column, the palette box, the volume
    # and brightness pill. And the overlay's system tiles: a tile, a wide slider tile, the round icon on
    # one, an icon glyph, and the track along a slider tile's bottom edge.
    size = {
      row = 40;
      control = 44;
      dot = 8;
      toast = 360;
      palette = 760;
      # The volume and brightness pill (shell/osd).
      osd = 248;
      tile = 88;
      slider = 56;
      tileIcon = 28;
      icon = 16;
      track = 3;
      # The overlay's clock column while it lists the agenda (#261).
      agenda = 260;
      # A column of desktop widgets (#403), at most: on a narrow screen the
      # columns take a third of its width each.
      desktopColumn = 400;
      # The column holding the issues card, wider for its titles: also at
      # most a third of the screen.
      desktopWideColumn = 600;
      # The weather card's glyph for now (#406), beside the display type.
      weatherGlyph = 44;
    };

    # Glass: the surface colour at `opacity`, a border of `subtle` at
    # `borderOpacity`, a drop shadow, and a compositor blur of `blur`
    # (Hyprland's blur size; #34 wires it up).
    glass = {
      opacity = 0.78;
      borderOpacity = 0.55;
      blur = 14;
      shadow = {
        opacity = 0.5;
        radius = 40;
        offsetY = 16;
      };
    };

    # Durations in ms. fast: fades and hover. normal: toasts, the palette.
    # slow: the overlay shade, eased OutCubic. pulse: one half of the status
    # line's agent pulse. dwell: how long the pointer rests on the status line
    # before its labels show. The lock screen eases in over normal and its
    # content out over fast.
    motion = {
      fast = 120;
      normal = 220;
      slow = 300;
      pulse = 700;
      dwell = 150;
      # How long an emptied workspace waits before its desktop widgets fade
      # in (#403), so an app closing one window and opening the next never
      # flashes them. Was 400 ms; most of the second the widgets once took
      # to show was this and Hyprland's own fade of the new layer.
      grace = 250;
      # A busy tile's band (#532): one pass across the tile, then the rest
      # before the next.
      sweep = 1400;
      sweepRest = 600;
    };

    # Qt date/time formats: `23:04`, `Friday, 18 December`, and `Fri` (a
    # time later this week, as `Fri 09:00`).
    formats = {
      clock = "HH:mm";
      date = "dddd, d MMMM";
      weekday = "ddd";
    };
  };

  # The Theme singleton every QML file imports. Generated rather than read
  # from JSON at runtime: a palette change rebuilds the shell config, and the
  # home-manager switch restarts the unit.
  mkThemeQml =
    {
      palette,
      scale,
      fonts ? defaultFonts,
      # programs.strata.ui.reducedMotion: nothing moves (see motionMove).
      reducedMotion ? false,
    }:
    let
      t = tokens;
      str = s: builtins.toJSON s;
      num = toString;
      colourLines = lib.mapAttrsToList (name: hex: "    readonly property color ${name}: \"#${hex}\"") (
        roles palette
      );
      weights = {
        "200" = "Font.ExtraLight";
        "300" = "Font.Light";
        "400" = "Font.Normal";
        "500" = "Font.Medium";
        "600" = "Font.DemiBold";
        "700" = "Font.Bold";
      };
      fontLine =
        name: spec:
        let
          size = "Math.round(${num spec.size} * scale)";
          fields = [
            "family: ${spec.font}"
            "pixelSize: ${size}"
            "weight: ${weights.${num spec.weight}}"
          ]
          # em, as CSS writes it; Qt's letter spacing is in pixels.
          ++ lib.optional (spec ? tracking) "letterSpacing: ${num spec.tracking} * ${size}"
          ++ lib.optional (spec.uppercase or false) "capitalization: Font.AllUppercase";
        in
        "    readonly property font ${name}: Qt.font({ ${lib.concatStringsSep ", " fields} })";
      typeLines = map (name: fontLine name t.type.${name}) [
        "display"
        "lockClock"
        "title"
        "body"
        "label"
        "hint"
        "eyebrow"
        "terminal"
      ];
      bodySize = "Math.round(${num t.type.body.size} * scale)";
      scaled =
        prefix: attrs: names:
        map (n: "    readonly property real ${prefix}${n}: ${num attrs.${lib.toLower n}} * scale") names;
    in
    ''
      pragma Singleton
      // pragma must come before any blank line: Quickshell stops scanning for it there.
      // Generated by strata's nix/theme.nix. Do not edit.

      // strata's design tokens. Every QML file takes its colours, fonts,
      // sizes, radii and durations from here, so changing a token changes
      // it everywhere. Sizes already include `scale` (programs.strata.ui.scale);
      // QML never multiplies by it itself.
      //
      //   Text { font: Theme.title; color: Theme.foreground }
      //   Text { font: Theme.withFont(Theme.body, { weight: Font.Medium }) }
      //   Rectangle { radius: Theme.radiusCard; color: Theme.glass }
      //   Column { spacing: Theme.spaceS }
      //   NumberAnimation { duration: Theme.motionNormal }
      //   Text { text: Qt.formatTime(now, Theme.clockFormat) }

      import Quickshell
      import QtQuick

      Singleton {
          // Colour roles (nix/theme.nix `roles`): one meaning each. accent is
          // focus and position, notify (cyan) unread, attention (mauve,
          // base0E) an agent needs you. text2 and text3 are secondary and
          // tertiary text; subtle and muted are for lines and fills.
          // syntax* colour code by role (shell/agents/syntax.js).
      ${lib.concatStringsSep "\n" colourLines}

          // Project colours (nix/theme.nix `projectColours`), by the index
          // strata-core assigns each project (its `color`). Bright when the
          // project is active, at projectDimOpacity otherwise:
          //   color: Theme.projectColor(p.color); opacity: p.active ? 1 : Theme.projectDimOpacity
          readonly property list<color> projectColours: [${
            lib.concatMapStringsSep ", " (hex: "\"#${hex}\"") (projectColours palette)
          }]
          readonly property real projectDimOpacity: 0.45
          // The slot badge (shell/layout) while the pointer is over it: faint
          // enough to read the window under it.
          readonly property real slotBadgeFaded: 0.15
          function projectColor(index: int): color {
              const n = projectColours.length;
              return projectColours[((index % n) + n) % n];
          }

          // The hover variant of a colour: lifted toward the foreground by
          // hoverLift. A hovered status line segment and its label use it,
          // with motionFast.
          readonly property real hoverLift: 0.3
          function hovered(c: color): color {
              return Qt.tint(c, Qt.alpha(foreground, hoverLift));
          }

          readonly property real scale: ${num scale}

          // Font families, from programs.strata.fonts.
          readonly property string sans: ${str fonts.sans}
          readonly property string mono: ${str fonts.mono}

          // Type scale; lockClock is for the lock screen's clock alone.
          // Complete fonts: assign one whole (`font: Theme.body`).
          // A QML Text cannot take a font and then change one part of it, so
          // a variant goes through withFont. Usual colours: body text2, hint
          // and eyebrow text3, the rest foreground.
      ${lib.concatStringsSep "\n" typeLines}

          // The body size alone, in pixels, for what takes a number and not
          // a font (the design pages' CSS).
          readonly property real bodySize: ${bodySize}

          // `base` with some of its properties replaced:
          // Theme.withFont(Theme.title, { weight: Font.Normal }).
          function withFont(base: font, changes: var): font {
              return Qt.font(Object.assign({
                  family: base.family,
                  pixelSize: base.pixelSize,
                  weight: base.weight,
                  letterSpacing: base.letterSpacing,
                  capitalization: base.capitalization
              }, changes));
          }

          // Spacing steps: 4, 8, 12, 16, 24, 32.
      ${lib.concatStringsSep "\n" (
        scaled "space" t.space [
          "Xs"
          "S"
          "M"
          "L"
          "Xl"
          "Xxl"
        ]
      )}

          // Corner radii: chip, row, card, panel, palette. radiusPill rounds the ends
          // fully (Rectangle clamps a radius to half its shorter side).
      ${lib.concatStringsSep "\n" (
        scaled "radius" t.radius [
          "Chip"
          "Row"
          "Card"
          "Panel"
          "Palette"
        ]
      )}
          readonly property real radiusPill: 9999

          // Lines: borders and separators, never scaled.
          readonly property int hairline: 1
          // The status line, never scaled: it is a 3px line by design.
          readonly property int statusLineHeight: 3
          // The gap between two slots of the status line, never scaled.
          readonly property int statusLineGap: 2
          // The active project's tab in the overlay's strip: the line, thicker.
          readonly property int statusTabHeight: 5

          // Component sizes that more than one surface shares.
          // A list row (palette results, overlay projects).
          readonly property real rowHeight: ${num t.size.row} * scale
          // A text field or a button-height control.
          readonly property real controlHeight: ${num t.size.control} * scale
          // A status dot.
          readonly property real dotSize: ${num t.size.dot} * scale
          // The toast column and the palette box.
          readonly property real toastWidth: ${num t.size.toast} * scale
          readonly property real paletteWidth: ${num t.size.palette} * scale
          // The volume and brightness pill.
          readonly property real osdWidth: ${num t.size.osd} * scale
          // The overlay's system tiles: a tile and a wide slider tile, the
          // round icon on one (a button when filled), an icon glyph, and the
          // track along a slider tile's bottom edge.
          readonly property real tileHeight: ${num t.size.tile} * scale
          readonly property real sliderHeight: ${num t.size.slider} * scale
          readonly property real tileIconSize: ${num t.size.tileIcon} * scale
          readonly property real iconSize: ${num t.size.icon} * scale
          readonly property real trackHeight: ${num t.size.track} * scale
          // The overlay's clock column while it lists the day's events.
          readonly property real agendaWidth: ${num t.size.agenda} * scale
          // A column of desktop widgets, at most (#403).
          readonly property real desktopColumnWidth: ${num t.size.desktopColumn} * scale
          readonly property real desktopWideColumnWidth: ${num t.size.desktopWideColumn} * scale
          // The weather card's glyph for now (#406).
          readonly property real weatherGlyphSize: ${num t.size.weatherGlyph} * scale

          // Surfaces. Solid is `surface`. Glass is `surface` at
          // `glassOpacity` with a `glassBorder` hairline and a drop shadow;
          // Hyprland blurs what is behind it (blur size ${num t.glass.blur}).
          readonly property real glassOpacity: ${num t.glass.opacity}
          readonly property color glass: Qt.alpha(surface, glassOpacity)
          readonly property color glassBorder: Qt.alpha(subtle, ${num t.glass.borderOpacity})
          readonly property color shadow: Qt.rgba(0, 0, 0, ${num t.glass.shadow.opacity})
          readonly property real shadowRadius: ${num t.glass.shadow.radius} * scale
          readonly property real shadowOffsetY: ${num t.glass.shadow.offsetY} * scale

          // Motion, in ms. Fast: fades and hover. Normal: toasts, the palette.
          // Slow: the overlay shade, with motionEasing. Pulse: half of the
          // status line's agent pulse. The lock screen: normal to ease in,
          // fast to ease its content out.
          readonly property int motionFast: ${num t.motion.fast}
          readonly property int motionNormal: ${num t.motion.normal}
          readonly property int motionSlow: ${num t.motion.slow}
          readonly property int motionPulse: ${num t.motion.pulse}
          // The pointer rests this long on the status line before its labels show.
          readonly property int motionDwell: ${num t.motion.dwell}
          // An emptied workspace waits this long before its desktop widgets fade in.
          readonly property int motionGrace: ${num t.motion.grace}
          // A busy tile's band: one pass across it, then a rest off its edge.
          readonly property int motionSweep: ${num t.motion.sweep}
          readonly property int motionSweepRest: ${num t.motion.sweepRest}
          readonly property int motionEasing: Easing.OutCubic

          // Reduced motion (programs.strata.ui.reducedMotion), which the
          // Settings portal tells apps too. Nothing moves: no slide, scale
          // or growth, and loops (the agent pulse, the spinner) stand still.
          // Fades and colour changes stay, so nothing appears abruptly.
          //   NumberAnimation { duration: Theme.motionMove(Theme.motionFast) }  // a movement
          //   x: (1 - Theme.moved(root.reveal)) * width  // a movement driven by a fade's progress
          readonly property bool reducedMotion: ${lib.boolToString reducedMotion}
          function motionMove(ms: int): int {
              return reducedMotion ? 0 : ms;
          }
          function moved(progress: real): real {
              return reducedMotion ? 1 : progress;
          }

          // The one clock and date format: `23:04`, `Friday, 18 December`.
          readonly property string clockFormat: ${str t.formats.clock}
          readonly property string dateFormat: ${str t.formats.date}
          readonly property string weekdayFormat: ${str t.formats.weekday}
      }
    '';

  # The same roles for anything that is not QML (the daemon, scripts), with
  # the fonts and the unscaled tokens. `appearance` is what strata-core's
  # Settings portal serves apps (#287): the scheme, the accent, the
  # contrast and whether motion is reduced.
  mkThemeJson =
    {
      palette,
      scale,
      fonts ? defaultFonts,
      reducedMotion ? false,
    }:
    builtins.toJSON {
      colours = lib.mapAttrs (_: hex: "#${hex}") (roles palette);
      projectColours = map (hex: "#${hex}") (projectColours palette);
      appearance = {
        colorScheme = scheme palette;
        accent = "#${(roles palette).accent}";
        # strata's surfaces have no high-contrast variant.
        contrast = "normal";
        inherit reducedMotion;
      };
      inherit scale fonts tokens;
    };

  # The same roles and unscaled tokens as CSS custom properties on `:root`,
  # for the docs site (nix/docs-site.nix), so its pages and illustrations
  # are drawn in the shell's own colours and sizes. Names are the roles and
  # tokens in kebab case: `--surface-high`, `--text-2`, `--project-3`,
  # `--type-title-size`, `--space-m`, `--radius-card`, `--size-toast`,
  # `--glass`, `--motion-normal`. Sizes are px, durations ms.
  mkThemeCss =
    {
      palette,
      fonts ? defaultFonts,
    }:
    let
      t = tokens;
      # surfaceHigh -> surface-high, text2 -> text-2.
      kebab =
        s:
        lib.concatMapStrings (
          c:
          if lib.toLower c != c then
            "-${lib.toLower c}"
          else if builtins.match "[0-9]" c != null then
            "-${c}"
          else
            c
        ) (lib.stringToCharacters s);
      num = builtins.toJSON;
      px = n: "${num n}px";
      rgba =
        hex: alpha:
        let
          channel = i: toString (lib.fromHexString (builtins.substring (2 * i) 2 hex));
        in
        "rgba(${channel 0}, ${channel 1}, ${channel 2}, ${num alpha})";
      decl = name: value: "  --${name}: ${value};";
      group =
        prefix: f: attrs:
        lib.mapAttrsToList (n: v: decl "${prefix}-${kebab n}" (f v)) attrs;
      c = roles palette;
      typeLines = lib.concatLists (
        lib.mapAttrsToList (
          name: spec:
          [
            (decl "type-${kebab name}-font" "var(--font-${spec.font})")
            (decl "type-${kebab name}-size" (px spec.size))
            (decl "type-${kebab name}-weight" (num spec.weight))
          ]
          ++ lib.optional (spec ? tracking) (decl "type-${kebab name}-tracking" "${num spec.tracking}em")
        ) t.type
      );
    in
    ''
      /* Generated by strata's nix/theme.nix (mkThemeCss). Do not edit. */
      :root {
      ${lib.concatStringsSep "\n" (
        lib.mapAttrsToList (n: hex: decl (kebab n) "#${hex}") c
        ++ lib.imap1 (i: hex: decl "project-${toString i}" "#${hex}") (projectColours palette)
        ++ [
          (decl "font-sans" ''"${fonts.sans}", system-ui, sans-serif'')
          (decl "font-mono" ''"${fonts.mono}", ui-monospace, monospace'')
        ]
        ++ typeLines
        ++ group "space" px t.space
        ++ group "radius" px t.radius
        ++ group "size" px t.size
        ++ [
          (decl "glass" (rgba c.surface t.glass.opacity))
          (decl "glass-border" (rgba c.subtle t.glass.borderOpacity))
          (decl "glass-blur" (px t.glass.blur))
          (decl "shadow" "0 ${px t.glass.shadow.offsetY} ${px t.glass.shadow.radius} rgba(0, 0, 0, ${num t.glass.shadow.opacity})")
        ]
        ++ group "motion" (ms: "${toString ms}ms") t.motion
      )}
      }
    '';

  # Alacritty's `colors` table. The ANSI slots follow base16's own terminal
  # mapping (base08 to base0F are the red to cyan hues, base05 white); the
  # bright row differs only where base16 does, in black (base03, so dim text
  # stays legible) and white (base07).
  mkAlacritty =
    palette:
    let
      c = roles palette;
      hex = lib.mapAttrs (_: h: "#${h}");
    in
    {
      primary = hex {
        inherit (c) background foreground;
      };
      cursor = hex {
        text = c.background;
        cursor = c.foreground;
      };
      selection = hex {
        text = c.foreground;
        background = c.surfaceHigh;
      };
      normal = hex {
        black = palette.base00;
        red = palette.base08;
        green = palette.base0B;
        yellow = palette.base0A;
        blue = palette.base0D;
        magenta = palette.base0E;
        cyan = palette.base0C;
        white = palette.base05;
      };
      bright = hex {
        black = palette.base03;
        red = palette.base08;
        green = palette.base0B;
        yellow = palette.base0A;
        blue = palette.base0D;
        magenta = palette.base0E;
        cyan = palette.base0C;
        white = palette.base07;
      };
    };

  # The same colours as a Konsole colour scheme file, which QMLTermWidget
  # reads (the scratch panel, shell/scratch/ScratchPanel.qml): Color0-7 and
  # their Intense row are mkAlacritty's normal and bright rows. The panel
  # paints no background of its own (the glass shows through), so
  # Background only colours what a program draws in the default background
  # reversed.
  mkTermColorScheme =
    palette:
    let
      a = mkAlacritty palette;
      # "#rrggbb" to Konsole's "r,g,b".
      rgb =
        colour:
        lib.concatMapStringsSep ","
          (i: toString (lib.fromHexString (builtins.substring (1 + 2 * i) 2 colour)))
          [
            0
            1
            2
          ];
      entry = name: colour: ''
        [${name}]
        Color=${rgb colour}
      '';
      order = [
        "black"
        "red"
        "green"
        "yellow"
        "blue"
        "magenta"
        "cyan"
        "white"
      ];
    in
    lib.concatStrings (
      [
        (entry "Foreground" a.primary.foreground)
        (entry "ForegroundIntense" a.bright.white)
        (entry "Background" a.primary.background)
        (entry "BackgroundIntense" a.bright.black)
      ]
      ++ lib.imap0 (i: name: entry "Color${toString i}" a.normal.${name}) order
      ++ lib.imap0 (i: name: entry "Color${toString i}Intense" a.bright.${name}) order
      ++ [
        ''
          [General]
          Description=Strata
          Opacity=1
        ''
      ]
    );

  # The text colour for something drawn on `hex` (a button in the accent, a
  # destructive action): the background or the foreground, whichever is
  # further from it in brightness. Pastel accents (Catppuccin's) take the
  # dark one, saturated accents the light one, on a dark or a light palette.
  onColour =
    palette: hex:
    let
      c = roles palette;
      distance =
        other:
        let
          d = brightness other - brightness hex;
        in
        if d < 0 then -d else d;
    in
    if distance c.background >= distance c.foreground then c.background else c.foreground;

  # Halfway between the background and the surface: the third step a
  # three-pane window or a list's alternate rows need.
  surfaceLow = palette: mix 1 2 (roles palette).surface (roles palette).background;

  # libadwaita's named colours from the palette (#447), as `@define-color`
  # lines for GTK's user stylesheet: GTK 4 and libadwaita take them as they
  # are, GTK 3 through the adw-gtk3 theme, which is drawn from the same
  # names. Colours libadwaita derives (borders, shades, scrims) are left to
  # it: they are translucent or taken from the text colour, and hold on any
  # palette. strata's `notify` and `attention` mean something only in the
  # shell and are not handed to apps.
  gtkColours =
    palette:
    let
      c = roles palette;
      on = onColour palette;
      # A status colour: as text or an icon, as a background, and the text
      # on that background.
      status = name: hex: {
        "${name}_color" = hex;
        "${name}_bg_color" = hex;
        "${name}_fg_color" = on hex;
      };
    in
    {
      window_bg_color = c.background;
      window_fg_color = c.foreground;
      # Flat header bars: strata's own windows have no second chrome colour.
      headerbar_bg_color = c.background;
      headerbar_fg_color = c.foreground;
      headerbar_backdrop_color = c.background;
      view_bg_color = c.surface;
      view_fg_color = c.foreground;
      sidebar_bg_color = c.surface;
      sidebar_fg_color = c.foreground;
      sidebar_backdrop_color = c.surface;
      secondary_sidebar_bg_color = surfaceLow palette;
      secondary_sidebar_fg_color = c.foreground;
      secondary_sidebar_backdrop_color = surfaceLow palette;
      dialog_bg_color = c.surface;
      dialog_fg_color = c.foreground;
      card_bg_color = c.surfaceHigh;
      card_fg_color = c.foreground;
      popover_bg_color = c.surfaceHigh;
      popover_fg_color = c.foreground;
    }
    // status "accent" c.accent
    // status "destructive" c.error
    // status "success" c.ok
    // status "warning" c.warn
    // status "error" c.error;

  mkGtkCss =
    palette:
    ''
      /* Generated by strata's nix/theme.nix (mkGtkCss). */
    ''
    + lib.concatStrings (
      lib.mapAttrsToList (name: hex: "@define-color ${name} #${hex};\n") (gtkColours palette)
    );

  # QPalette's roles, in Qt's order (QPalette::ColorRole): the order a qt5ct
  # colour scheme lists its colours in. Accent (Qt 6.6) is last, so the same
  # list serves Qt 5, which reads the first 21.
  qtRoles = [
    "WindowText"
    "Button"
    "Light"
    "Midlight"
    "Dark"
    "Mid"
    "Text"
    "BrightText"
    "ButtonText"
    "Base"
    "Window"
    "Shadow"
    "Highlight"
    "HighlightedText"
    "Link"
    "LinkVisited"
    "AlternateBase"
    "NoRole"
    "ToolTipBase"
    "ToolTipText"
    "PlaceholderText"
    "Accent"
  ];

  # A QPalette from the palette (#447), by role: `active` (and inactive: a
  # window out of focus is not redrawn in other colours) and `disabled`,
  # where text is tertiary. Light to Shadow are the shades a style bevels
  # and outlines with, from lightest to darkest. LinkVisited is the one
  # borrowed meaning: mauve, as browsers have it.
  qtPalette =
    palette:
    let
      c = roles palette;
      active = {
        Window = c.background;
        WindowText = c.foreground;
        Base = c.surface;
        AlternateBase = surfaceLow palette;
        Text = c.foreground;
        BrightText = c.foreground;
        PlaceholderText = c.text3;
        Button = c.surfaceHigh;
        ButtonText = c.foreground;
        ToolTipBase = c.surface;
        ToolTipText = c.foreground;
        Highlight = c.accent;
        HighlightedText = onColour palette c.accent;
        Accent = c.accent;
        Link = c.accent;
        LinkVisited = c.attention;
        Light = c.subtle;
        Midlight = c.surfaceHigh;
        Mid = c.muted;
        Dark = mix 1 3 "000000" c.background;
        Shadow = mix 2 3 "000000" c.background;
        NoRole = "000000";
      };
    in
    {
      inherit active;
      disabled = active // {
        WindowText = c.text3;
        Text = c.text3;
        ButtonText = c.text3;
      };
    };

  # The same as a qt5ct colour scheme, the file qt6ct, qt5ct and
  # hyprqt6engine all load: one row per colour group, each colour as
  # #AARRGGBB.
  mkQtColors =
    palette:
    let
      p = qtPalette palette;
      row = group: lib.concatMapStringsSep ", " (role: "#ff${group.${role}}") qtRoles;
    in
    ''
      [ColorScheme]
      active_colors=${row p.active}
      disabled_colors=${row p.disabled}
      inactive_colors=${row p.active}
    '';

  # hyprtoolkit's palette (hypr/hyprtoolkit.conf), for Hyprland's own
  # dialogs and the apps built on it (#447). Its colours are 0xAARRGGBB.
  # alternate_base is what it draws buttons and borders in.
  mkHyprtoolkit =
    {
      palette,
      fonts ? defaultFonts,
      iconTheme ? null,
    }:
    let
      c = roles palette;
      colour = hex: "0xff${hex}";
    in
    ''
      # Generated by strata's nix/theme.nix (mkHyprtoolkit).
      background = ${colour c.background}
      base = ${colour c.surface}
      alternate_base = ${colour c.surfaceHigh}
      text = ${colour c.foreground}
      bright_text = ${colour c.foreground}
      link_text = ${colour c.accent}
      accent = ${colour c.accent}
      accent_secondary = ${colour (mix 2 3 c.accent c.background)}
      font_family = ${fonts.sans}
      font_family_monospace = ${fonts.mono}
    ''
    + lib.optionalString (iconTheme != null) ''
      icon_theme = ${iconTheme}
    '';

  # strata's boot splash: a Plymouth script theme, for the NixOS
  # module's programs.strata.plymouth. Returns the files nix/plymouth.nix
  # builds the theme from: `images`, SVGs it renders to PNG (named
  # <image>.svg, or <image>-<scale>.svg at each of `scales`), `constants`,
  # the script's header (nix/plymouth/strata.script follows it), and
  # `plymouth`, the theme file, with @themeDir@ for its directory.
  #
  # Everything is drawn as images, the hint lines too, so the initrd needs no
  # font. The background is the lock screen's (shell/lock/Background.qml):
  # its radial gradient, rendered once at 1920x1080 and scaled to the screen
  # by the script, which keeps the gradient's proportions as the QML does.
  # The passphrase field is the lock screen's field (LockSurface.qml), with
  # its tokens; the line is the status line's track, with the busy tile's
  # band (shell/overlay/Tile.qml) sweeping along it.
  mkPlymouth =
    {
      palette,
      # Nothing moves: the line is still and the cursor does not blink.
      reducedMotion ? false,
      # 1, 2 or 3; null lets the script pick one from the screen's height.
      scale ? null,
    }:
    let
      c = roles palette;
      t = tokens;
      n = toString;
      hash = hex: "#${hex}";
      scales = [
        1
        2
        3
      ];
      # Plymouth refreshes at 50 Hz: a duration in frames.
      frames = ms: ms / 20;
      channel = hex: i: n (lib.fromHexString (builtins.substring (2 * i) 2 hex) / 255.0);

      svg = w: h: body: ''
        <svg xmlns="http://www.w3.org/2000/svg" width="${n w}" height="${n h}" viewBox="0 0 ${n w} ${n h}">
        ${body}
        </svg>
      '';

      # The lock screen's gradient: an ellipse with radii of 1.2 widths and
      # 0.9 heights at 30%/20%, from the accent blended 14% into the
      # background, through the background at 0.55, to a crust 42% of the
      # way to black.
      bgW = 1920;
      bgH = 1080;
      cx = bgW * 3 / 10;
      cy = bgH / 5;
      background = svg bgW bgH ''
        <defs>
          <radialGradient id="g" gradientUnits="userSpaceOnUse" cx="${n cx}" cy="${n cy}" r="${n (bgW * 6 / 5)}"
            gradientTransform="translate(0 ${n cy}) scale(1 ${n (bgH * 9.0 / (bgW * 12.0))}) translate(0 -${n cy})">
            <stop offset="0" stop-color="${hash (mix 7 50 c.accent c.background)}"/>
            <stop offset="0.55" stop-color="${hash c.background}"/>
            <stop offset="1" stop-color="${hash (mix 21 50 "000000" c.background)}"/>
          </radialGradient>
        </defs>
        <rect width="${n bgW}" height="${n bgH}" fill="url(#g)"/>
      '';

      # The field: control height, card radius, surfaceHigh at the glass
      # opacity, and a hairline (1px at every scale, as in the QML) of the
      # glass border, the accent while unlocking, or the error colour.
      fieldWidth = t.size.toast;
      field =
        stroke: strokeOpacity: s:
        let
          w = fieldWidth * s;
          h = t.size.control * s;
        in
        svg w h ''
          <rect x="0.5" y="0.5" width="${n (w - 1)}" height="${n (h - 1)}" rx="${n (t.radius.card * s - 0.5)}"
            fill="${hash c.surfaceHigh}" fill-opacity="${n t.glass.opacity}"
            stroke="${hash stroke}" stroke-opacity="${n strokeOpacity}" stroke-width="1"/>
        '';

      dot =
        s:
        let
          d = t.size.dot * s;
        in
        svg d d
          ''<circle cx="${n (d / 2.0)}" cy="${n (d / 2.0)}" r="${n (d / 2.0)}" fill="${hash c.foreground}"/>'';

      # One line in the hint type, lower case as on the lock screen, as wide
      # as the field and left-aligned under it.
      hintHeight = 16;
      hint =
        colour: text: s:
        let
          spec = t.type.hint;
        in
        svg (fieldWidth * s) (hintHeight * s) ''
          <text x="0" y="${n (12 * s)}" font-family="${defaultFonts.${spec.font}}" font-size="${n (spec.size * s)}"
            font-weight="${n spec.weight}" fill="${hash colour}">${text}</text>
        '';

      # The busy band's profile (Tile.qml's alphaAt), at full strength.
      band = svg 256 1 ''
        <defs>
          <linearGradient id="b">
            <stop offset="0" stop-color="${hash c.accent}" stop-opacity="0"/>
            <stop offset="0.25" stop-color="${hash c.accent}" stop-opacity="0.45"/>
            <stop offset="0.5" stop-color="${hash c.accent}" stop-opacity="1"/>
            <stop offset="0.75" stop-color="${hash c.accent}" stop-opacity="0.45"/>
            <stop offset="1" stop-color="${hash c.accent}" stop-opacity="0"/>
          </linearGradient>
        </defs>
        <rect width="256" height="1" fill="url(#b)"/>
      '';

      scaled =
        name: f:
        lib.listToAttrs (
          map (s: {
            name = "${name}-${n s}.svg";
            value = f s;
          }) scales
        );
    in
    {
      inherit scales;

      images = {
        "background.svg" = background;
        "accent.svg" = svg 1 1 ''<rect width="1" height="1" fill="${hash c.accent}"/>'';
        "band.svg" = band;
      }
      // scaled "field-normal" (field c.subtle t.glass.borderOpacity)
      // scaled "field-checking" (field c.accent 1)
      // scaled "field-error" (field c.error 1)
      // scaled "dot" dot
      // scaled "hint-prompt" (hint c.text3 "type the disk passphrase")
      // scaled "hint-checking" (hint c.text3 "unlocking…")
      // scaled "hint-error" (hint c.error "wrong passphrase · try again");

      constants = ''
        # Generated by strata's nix/theme.nix (mkPlymouth).
        strata.scale = ${n (if scale == null then 0 else scale)};
        strata.still = ${if reducedMotion then "1" else "0"};
        strata.background.red = ${channel c.background 0};
        strata.background.green = ${channel c.background 1};
        strata.background.blue = ${channel c.background 2};
        strata.frames.sweep = ${n (frames t.motion.sweep)};
        strata.frames.rest = ${n (frames t.motion.sweepRest)};
        strata.frames.fast = ${n (frames t.motion.fast)};
        # The lock's cursor blink (cursorFlashTime / 2), and how long
        # "unlocking…" waits for another prompt before it fades out.
        strata.frames.blink = 25;
        strata.frames.settle = 150;
        strata.size.track = ${n t.size.track};
        strata.size.dot = ${n t.size.dot};
        strata.size.gap = ${n t.space.s};
        strata.size.padding = ${n t.space.l};
        strata.size.cursorWidth = 2;
        strata.size.cursorHeight = ${n t.space.l};
        strata.band.span = 0.45;
        strata.line.track = 0.14;
        strata.line.still = 0.38;
      '';

      plymouth = ''
        [Plymouth Theme]
        Name=strata
        Description=strata's boot splash
        ModuleName=script

        [script]
        ImageDir=@themeDir@
        ScriptFile=@themeDir@/strata.script
      '';
    };
}
