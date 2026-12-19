# The Quickshell configuration: the QML under shell/ plus a generated
# Theme.qml.
#
# The palette, scale and font families are override arguments
# (`themePalette`, `uiScale`, `uiFonts`; not `palette`, which callPackage
# would fill with the nixpkgs package of that name), so the home-manager
# module recolours the shell with `.override { themePalette = ...; }` and
# only this runCommand is rebuilt. `uiFonts` holds family names only
# ({ sans, mono }); the module installs the fonts themselves. Run a build directly with
# `quickshell -p result/share/strata/shell`.
{
  lib,
  runCommand,
  themePalette ? (import ./theme.nix { inherit lib; }).defaultPalette,
  uiScale ? 1.0,
  uiFonts ? (import ./theme.nix { inherit lib; }).defaultFonts,
}:
let
  theme = import ./theme.nix { inherit lib; };

  src = lib.fileset.toSource {
    root = ../shell;
    # shell/lock is the lock screen, a separate Quickshell instance with its
    # own package (nix/lock.nix).
    fileset = lib.fileset.difference (lib.fileset.fileFilter (
      file: file.hasExt "qml"
    ) ../shell) ../shell/lock;
  };
in
runCommand "strata-shell-0.1.0"
  {
    themeQml = theme.mkThemeQml {
      palette = themePalette;
      scale = uiScale;
      fonts = uiFonts;
    };
    passAsFile = [ "themeQml" ];

    passthru = { inherit themePalette uiScale uiFonts; };

    meta = {
      description = "Quickshell configuration for the strata desktop";
      homepage = "https://github.com/calebstewart/strata";
      platforms = lib.platforms.linux;
    };
  }
  ''
    dir=$out/share/strata/shell
    mkdir -p "$dir"
    cp -r ${src}/. "$dir"
    cp "$themeQmlPath" "$dir/Theme.qml"
  ''
