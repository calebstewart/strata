# Coding agents: the hooks through which agent CLIs report to strata-core,
# and the agent host (strata-sidecar.service) that runs the agents strata
# starts itself.
#
# Claude Code is configured through home-manager's own `programs.claude-code`
# module: strata adds its hooks to `programs.claude-code.settings.hooks`,
# where list values from several modules are concatenated, so the user's own
# hooks stay as they are. strata never writes ~/.claude/settings.json itself.
# Without that module (an older home-manager, or Claude Code configured by
# hand), docs/agents.md has the JSON to paste, and
# `programs.strata.agents.claudeCode.hooks` holds the same thing for Nix
# users who write the file some other way.
#
# Declares its own options (like spaces.nix), since they only matter here.
{
  lib,
  config,
  options,
  ...
}:
let
  cfg = config.programs.strata;
  cc = cfg.agents.claudeCode;
  host = cfg.agents.host;

  # The Claude Code the agent host runs: programs.claude-code's, when it
  # has a package.
  claudeCodePackage =
    if (config.programs.claude-code.enable or false) then
      config.programs.claude-code.package or null
    else
      null;

  # Whether this home-manager has a Claude Code module at all. Checked on
  # `options`, not `config`, so the definitions below can depend on it.
  hasClaudeCodeModule = options.programs ? claude-code;

  # The hook is read-only and never fails or prints (see
  # crates/strata/src/hook.rs), so one handler for every event, without a
  # matcher, is safe: it cannot change what Claude Code does.
  hooks = lib.genAttrs cc.events (_: [
    {
      hooks = [
        {
          type = "command";
          command = "${lib.getExe' cfg.package "strata"} agent hook --adapter claude-code";
          # A backstop: the hook gives up on strata-core after a second by
          # itself.
          timeout = 5;
        }
      ];
    }
  ]);
in
{
  options.programs.strata.agents.claudeCode = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = config.programs.claude-code.enable or false;
      defaultText = lib.literalExpression "config.programs.claude-code.enable";
      description = ''
        Report Claude Code sessions to strata-core, which shows their state
        (running, needs permission, waiting for input, done, failed) in the
        status line and the overlay. Adds a `strata agent hook` command hook
        for each of {option}`events` to
        {option}`programs.claude-code.settings.hooks`, next to any hooks
        you define there. Read-only: the hook never answers a permission
        prompt and never blocks Claude Code, even when strata-core is down.

        Needs home-manager's `programs.claude-code` module, enabled. Without
        it, add the hooks by hand (docs/agents.md, or
        {option}`programs.strata.agents.claudeCode.hooks`).
      '';
    };

    events = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [
        "SessionStart"
        "UserPromptSubmit"
        "PreToolUse"
        "PermissionRequest"
        "PermissionDenied"
        "PostToolUse"
        "PostToolUseFailure"
        "Notification"
        "Stop"
        "StopFailure"
        "Interrupt"
        "PreCompact"
        "PostCompact"
        "CwdChanged"
        "SessionEnd"
      ];
      description = ''
        The Claude Code hook events forwarded to strata-core. The default is
        every event the adapter reads; docs/agents.md says what each one
        means. Trim it for a Claude Code release that does not know one of
        them. Fewer events mean coarser states, not wrong ones: the state
        catches up with the next event that is sent.
      '';
    };

    hooks = lib.mkOption {
      type = lib.types.attrsOf (lib.types.listOf lib.types.attrs);
      readOnly = true;
      default = hooks;
      defaultText = lib.literalMD "a `strata agent hook` handler for each of `events`";
      description = ''
        The value strata adds to Claude Code's `hooks` setting, for writing
        it into a settings file yourself (`builtins.toJSON`). Set by the
        module; read it, do not set it.
      '';
    };
  };

  options.programs.strata.agents.spend = {
    weeklyAlertUsd = lib.mkOption {
      type = lib.types.nullOr lib.types.number;
      default = null;
      example = 50;
      description = ''
        A notification when what agents spent this week (the overlay's
        Spend tile, an estimate from API list prices) passes this many US
        dollars, once a week. `null`: none.
      '';
    };
  };

  options.programs.strata.agents.host = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = config.programs.claude-code.enable or false;
      defaultText = lib.literalExpression "config.programs.claude-code.enable";
      description = ''
        Run the agent host, `strata-sidecar.service`: one process under
        `strata.target` that runs every agent strata starts itself
        (`agent.spawn`), each a Claude Code session driven through the Agent
        SDK. Agents in terminals do not need it.

        A switch does not restart it (that would stop hosted agents
        mid-turn). strata-core restarts it onto the new build once no hosted
        agent is busy, and until then the agent window and the inbox say
        it is out of date.

        It uses the Claude Code login already on this machine (or an API key
        in the user manager's environment); strata adds no login of its own.
      '';
    };

    claude = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = if claudeCodePackage == null then null else lib.getExe claudeCodePackage;
      defaultText = lib.literalMD "`programs.claude-code.package`'s `claude`, if it has one; otherwise `null`";
      example = "/home/me/.local/bin/claude";
      description = ''
        The Claude Code executable the agent host runs, and that a hand-off
        (`strata agent hand-off`) resumes the session with in a terminal.
        `null` lets the Agent SDK look for `claude` on the user manager's
        `PATH`, and hand-offs run `claude` from it too.
      '';
    };
  };

  config = lib.mkMerge [
    (lib.mkIf (cfg.enable && cc.enable) (
      lib.mkMerge [
        (lib.optionalAttrs hasClaudeCodeModule {
          programs.claude-code.settings.hooks = hooks;
        })
        {
          warnings =
            lib.optional (!hasClaudeCodeModule) ''
              programs.strata.agents.claudeCode is enabled, but this home-manager has no
              programs.claude-code module to add the hooks to. Add them to
              ~/.claude/settings.json by hand (see strata's docs/agents.md).''
            ++ lib.optional (hasClaudeCodeModule && !(config.programs.claude-code.enable or false)) ''
              programs.strata.agents.claudeCode is enabled but programs.claude-code is not,
              so the hooks are not written. Enable programs.claude-code (its package may be
              null if Claude Code is installed another way), or add the hooks by hand (see
              strata's docs/agents.md).'';
        }
      ]
    ))

    (lib.mkIf (cfg.enable && host.enable) {
      home.packages = [ cfg.sidecarPackage ];

      systemd.user.services.strata-sidecar = {
        Unit = {
          Description = "strata agent host (hosted Claude Code agents)";
          PartOf = [ "strata.target" ];
          After = [ "strata-core.service" ];
          Wants = [ "strata-core.service" ];
          # Restarting it stops every hosted agent mid-turn (their Claude
          # Code processes are in this unit's cgroup), so a switch leaves the
          # running one alone. strata-core, which a switch does restart,
          # knows the new build (`agentHost.build` in its config) and
          # restarts this unit onto it once no hosted agent is busy.
          X-RestartIfChanged = false;
        };
        Service = {
          ExecStart =
            lib.getExe cfg.sidecarPackage
            + lib.optionalString (host.claude != null) " --claude ${lib.escapeShellArg host.claude}";
          Restart = "on-failure";
        };
        Install.WantedBy = [ "strata.target" ];
      };
    })
  ];
}
