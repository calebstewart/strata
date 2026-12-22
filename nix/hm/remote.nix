# Remote access (#260, docs/proposals/phone-approvals.md): strata-remote, the
# bridge that sends hosted agents' permission requests and questions to a
# private Discord server, and takes the answers from your phone.
#
# Only the bridge is installed here. Nothing about Discord is: the bot's
# token goes into the login keyring, and the settings into strata's
# database, from the setup dialog (a session's Remote chip, or "Remote
# access: reconfigure" in the palette).
#
# Declares its own options (like agents.nix), since they only matter here.
{
  lib,
  config,
  ...
}:
let
  cfg = config.programs.strata;
in
{
  options.programs.strata.agents.remote = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Remote access: answer hosted agents' permission requests and
        questions from your phone, through a private Discord server and a
        bot of your own (`strata-remote.service`). Off by default.

        Turning it on installs the bridge only. Set it up from strata: a
        session's Remote chip, or "Remote access: reconfigure" in the
        palette, asks for the bot's token (kept in the login keyring) and
        a few settings. Each session is then switched on by itself.

        Discord can read everything the bot posts: commands, paths, session
        titles. See docs/agents.md#remote-access.
      '';
    };
  };

  config = lib.mkIf (cfg.enable && cfg.agents.remote.enable && cfg.agents.host.enable) {
    systemd.user.services.strata-remote = {
      Unit = {
        Description = "strata remote access (Discord bridge)";
        PartOf = [ "strata.target" ];
        After = [ "strata-core.service" ];
        Wants = [ "strata-core.service" ];
      };
      Service = {
        ExecStart = lib.getExe' cfg.package "strata-remote";
        Restart = "on-failure";
        RestartSec = 5;
      };
      Install.WantedBy = [ "strata.target" ];
    };
  };
}
