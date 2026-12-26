# The NixOS module (#244), evaluated in a minimal NixOS configuration: a
# charge limit becomes UPower's hwdb entry and turns UPower on, and without
# one the module adds nothing for it. polkit (#359) is on by default, with
# its agent-helper socket, and stays off with polkit.enable = false. dconf
# (#418) is always on. The session (#445) is off by default; on, it turns
# programs.hyprland on and adds a `strata` session whose command execs the
# user's ~/.config/strata/session and fails without it.
{
  pkgs,
  nixpkgs,
  nixosModule,
}:
let
  eval =
    strata:
    (nixpkgs.lib.nixosSystem {
      inherit (pkgs.stdenv.hostPlatform) system;
      modules = [
        nixosModule
        {
          boot.loader.grub.enable = false;
          fileSystems."/".device = "nodev";
          system.stateVersion = "25.11";
          programs.strata = strata;
        }
      ];
    }).config;
  limited = eval { chargeLimit = 85; };
  plain = eval { };
  noPolkit = eval { polkit.enable = false; };
  session = eval { session.enable = true; };
  providesStrata = p: (p.providedSessions or [ ]) == [ "strata" ];
  sessionPackage =
    pkgs.lib.findFirst providesStrata null
      session.services.displayManager.sessionPackages;
  sessionCommand = session.programs.strata.session.command;
in
assert limited.services.upower.enable;
assert pkgs.lib.hasInfix "battery:*:*:dmi:*\n CHARGE_LIMIT=75,85\n" limited.services.udev.extraHwdb;
assert plain.services.udev.extraHwdb == "";
assert !plain.services.upower.enable;
assert plain.security.polkit.enable;
assert plain.systemd.sockets ? "polkit-agent-helper";
assert !noPolkit.security.polkit.enable;
assert plain.programs.dconf.enable;
assert !plain.programs.hyprland.enable;
assert !pkgs.lib.any providesStrata plain.services.displayManager.sessionPackages;
assert session.programs.hyprland.enable;
assert sessionPackage != null;
pkgs.runCommand "strata-nixos-module" { } ''
  entry=${sessionPackage}/share/wayland-sessions/strata.desktop
  grep -qxF 'Exec=${sessionCommand}' "$entry" \
    || { echo "strata.desktop does not run session.command"; cat "$entry"; exit 1; }
  grep -qxF 'DesktopNames=strata;Hyprland' "$entry" \
    || { echo "strata.desktop lacks DesktopNames"; cat "$entry"; exit 1; }

  # With the user's command in place, the session execs it with its
  # arguments, under XDG_CONFIG_HOME or ~/.config.
  export HOME=$PWD/home
  mkdir -p "$HOME/.config/strata" "$PWD/xdg/strata"
  printf '#!/bin/sh\necho "home $*"\n' >"$HOME/.config/strata/session"
  printf '#!/bin/sh\necho "xdg $*"\n' >"$PWD/xdg/strata/session"
  chmod +x "$HOME/.config/strata/session" "$PWD/xdg/strata/session"
  test "$(${sessionCommand} a b)" = "home a b" \
    || { echo "session.command does not exec ~/.config/strata/session"; exit 1; }
  test "$(XDG_CONFIG_HOME=$PWD/xdg ${sessionCommand} c)" = "xdg c" \
    || { echo "session.command ignores XDG_CONFIG_HOME"; exit 1; }

  # Without it, the login fails: no fallback to an unlocked compositor.
  rm "$HOME/.config/strata/session"
  if ${sessionCommand} 2>err; then
    echo "session.command succeeds without the user's command"; exit 1
  fi
  grep -q 'is missing' err || { echo "no message for a missing command"; cat err; exit 1; }
  touch $out
''
