# Night light (#252): hyprsunset's warm tint, which strata-core turns on and
# off by its schedule or by hand (crates/strata-core/src/nightlight).
#
# hyprsunset runs as strata-hyprsunset.service, started untinted
# (`--identity`) and with an empty config, so profiles of its own in
# ~/.config/hypr/hyprsunset.conf never fight strata-core's schedule. The
# empty config is found through XDG_CONFIG_HOME, which hyprsunset looks in
# first: its `--config` takes the path but does not step past it (0.4.0),
# so the path is then read as an unknown argument and it exits.
# strata-core tells it what to do over its socket; the settings reach
# strata-core in its config file (services.nix, `nightLight`).
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  nl = cfg.nightLight;

  end = lib.types.strMatching "([01]?[0-9]|2[0-3]):[0-5][0-9]|sunset|sunrise";

  # No profiles: strata-core decides when to tint. A directory to stand
  # for XDG_CONFIG_HOME, holding hypr/hyprsunset.conf.
  emptyConfigHome = pkgs.writeTextDir "hypr/hyprsunset.conf" "";
in
{
  options.programs.strata.nightLight = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Night light: a warm tint over every screen, from the overlay's
        tile, the palette, or {option}`schedule`. Runs hyprsunset. Turn
        this off to leave out the tile and hyprsunset, say to run
        `services.hyprsunset` yourself.
      '';
    };

    package = lib.mkPackageOption pkgs "hyprsunset" { };

    temperature = lib.mkOption {
      type = lib.types.ints.between 1000 20000;
      default = 4000;
      example = 3400;
      description = ''
        The tint's colour temperature, in kelvin. Lower is warmer; 6500 is
        about neutral.
      '';
    };

    schedule = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            from = lib.mkOption {
              type = end;
              example = "sunset";
              description = ''When it comes on: `"HH:MM"` (local time), `"sunset"` or `"sunrise"`.'';
            };
            to = lib.mkOption {
              type = end;
              example = "sunrise";
              description = ''When it goes off: `"HH:MM"` (local time), `"sunset"` or `"sunrise"`.'';
            };
          };
        }
      );
      default = null;
      example = {
        from = "sunset";
        to = "07:00";
      };
      description = ''
        When night light comes on and goes off by itself. `null` makes it a
        plain switch. Turning it on or off against the schedule lasts until
        the schedule's next change. Sunset and sunrise are worked out for
        {option}`location`.
      '';
    };

    location = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            latitude = lib.mkOption {
              type = lib.types.numbers.between (-90) 90;
              example = 51.5;
              description = "Degrees north (south is negative).";
            };
            longitude = lib.mkOption {
              type = lib.types.numbers.between (-180) 180;
              example = -0.1;
              description = "Degrees east (west is negative).";
            };
          };
        }
      );
      default = null;
      example = {
        latitude = 51.5;
        longitude = -0.1;
      };
      description = ''
        Where sunset and sunrise are worked out for. `null`: the main city
        of the system's time zone (tzdata's zone1970.tab), which in a wide
        zone can put them up to about an hour out.
      '';
    };
  };

  config = lib.mkIf (cfg.enable && nl.enable) {
    assertions = [
      {
        assertion = !(config.services.hyprsunset.enable or false);
        message = ''
          programs.strata.nightLight runs its own hyprsunset, and two cannot
          tint the screens at once. Turn off services.hyprsunset, or set
          programs.strata.nightLight.enable = false.
        '';
      }
    ];

    systemd.user.services.strata-hyprsunset = {
      Unit = {
        Description = "hyprsunset, strata's night light";
        PartOf = [ "strata.target" ];
        After = [ "graphical-session.target" ];
        ConditionEnvironment = "WAYLAND_DISPLAY";
      };
      Service = {
        ExecStart = "${lib.getExe' nl.package "hyprsunset"} --identity";
        Environment = [ "XDG_CONFIG_HOME=${emptyConfigHome}" ];
        Restart = "on-failure";
        RestartSec = 2;
      };
      Install.WantedBy = [ "strata.target" ];
    };
  };
}
