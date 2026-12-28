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
  pkgs,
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

  memory = host.memory;

  # The limits as systemd properties, unset ones left out.
  limits =
    l:
    lib.filterAttrs (_: v: v != null) {
      MemoryMax = l.max;
      MemoryHigh = l.high;
      MemorySwapMax = l.swapMax;
    };

  # Runs one Claude Code in a transient scope of its own, in
  # strata-agents.slice: the agent's claude, its MCP servers and every
  # process its tools start. A runaway tool is then OOM-killed inside its
  # agent's limit, and the agent, the other agents and the sidecar carry on
  # (OOMPolicy=continue: systemd's default, stop, would end the scope, and
  # did end the whole sidecar when the agents lived in its cgroup).
  # `systemd-run --scope` execs in place, so the Agent SDK's child is
  # claude itself: its stdio, signals and exit code are as before. Bound to
  # the sidecar, so stopping or restarting it still ends every agent first.
  # The sidecar names each scope with STRATA_AGENT and says which claude
  # to run with STRATA_AGENT_CLAUDE (its --claude, or the one the Agent
  # SDK would find; sidecar/strata_sidecar/scope.py), and falls back to
  # claude itself if this does not work. It is given the launcher's path
  # under ~/.config, not the store path: the sidecar outlives switches, so
  # new limits apply to the next agent started, and an old launcher is
  # never collected from under it.
  scopeArgs = [
    "--user"
    "--scope"
    "--quiet"
    "--collect"
    "--slice=strata-agents.slice"
  ]
  ++ map (p: "--property=${p}") (
    lib.mapAttrsToList (k: v: "${k}=${v}") (limits memory)
    ++ [
      "OOMPolicy=continue"
      "BindsTo=strata-sidecar.service"
      "After=strata-sidecar.service"
    ]
  );
  launcherPath = "${config.xdg.configHome}/strata/agent-launcher";
  launcher = pkgs.writeShellScript "strata-agent-claude" ''
    # Agents' processes go first in a machine-wide OOM. Raising the score
    # needs no privilege, and every child inherits it.
    echo 500 > /proc/self/oom_score_adj 2>/dev/null || :
    name=''${STRATA_AGENT:-misc}
    exec ${pkgs.systemd}/bin/systemd-run ${lib.escapeShellArgs scopeArgs} \
      --unit="strata-agent-$name-$$" --description="strata agent $name" \
      -- "''${STRATA_AGENT_CLAUDE:-claude}" "$@"
  '';

  # A memory size as systemd takes it: bytes, with K, M, G or T, a
  # percentage of RAM (of swap, for swapMax), or infinity.
  size = lib.types.nullOr (
    lib.types.strMatching "([0-9]+[KMGT]?|[0-9]+([.][0-9]+)?%|infinity)"
    // {
      description = "a size as systemd takes it (bytes, K/M/G/T, a percentage, infinity)";
    }
  );

  limitOptions = defaults: {
    max = lib.mkOption {
      type = size;
      default = defaults.max;
      example = "32G";
      description = ''
        The hard limit (`MemoryMax=`). Over it, the kernel kills the largest
        process inside, which is almost always the runaway tool, not
        Claude Code. `null`: none.
      '';
    };
    high = lib.mkOption {
      type = size;
      default = null;
      example = "40%";
      description = ''
        The throttling limit (`MemoryHigh=`): over it, processes are slowed
        down and memory is taken back from them. `null`: none, so a runaway
        is killed at {option}`max` rather than dragged out.
      '';
    };
    swapMax = lib.mkOption {
      type = size;
      default = null;
      example = "0";
      description = ''
        The swap the processes may use (`MemorySwapMax=`; a percentage is of
        the swap). At {option}`max` they swap first and are killed once this
        is used up too; `"0"` kills them at once. `null`: no limit.
      '';
    };
  };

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

  options.programs.strata.agents.keepAwake = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = config.programs.claude-code.enable or false;
      defaultText = lib.literalExpression "config.programs.claude-code.enable";
      description = ''
        Hold off suspend while an agent session is working: strata-core
        holds a logind `sleep` block (`systemd-inhibit --list` shows
        "Agent sessions working"), so the machine does not suspend
        mid-turn. The session still locks and the screens still turn off
        on the idle chain's schedule, and closing the lid still suspends.

        A session works while it runs a turn, or while a hosted session's
        background task or sub-agent runs. Waiting on you (a permission, a
        question) does not count, and neither does a turn not heard from
        for 30 minutes. Once work ends, the machine suspends at once if
        the idle time has passed. The keep-awake tile names the sessions.
      '';
    };

    maxHours = lib.mkOption {
      type = lib.types.nullOr lib.types.ints.positive;
      default = 4;
      description = ''
        The longest one session holds suspend off in a row, in hours. Past
        it, the session lets go until you next prompt or answer it, so a
        background task that never ends (a dev server) cannot keep the
        machine up for good. `null`: no limit.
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

    memory = limitOptions { max = "50%"; } // {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Run each hosted agent's Claude Code, and everything its tools
          start, in a scope of its own (`strata-agent-<session>-<pid>.scope`)
          in `strata-agents.slice`, with the limits below for each agent
          and {option}`total` for all of them. A runaway process is then
          killed within its agent's limit, and the agent host, the other
          agents and the desktop carry on. Percentages are of the machine's
          RAM.

          Needs the memory controller delegated to the user manager
          (`systemctl show user@$UID.service -p DelegateControllers`), as
          NixOS and most distributions do. Without it the scopes still run
          but the limits are not enforced, and the agent host logs a
          warning.

          `false`: agents run in `strata-sidecar.service`'s own cgroup, as
          before.
        '';
      };

      total = limitOptions { max = "75%"; };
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
          # Code processes are in this unit's cgroup, or in scopes bound to
          # it), so a switch leaves the running one alone. strata-core, which a switch does restart,
          # knows the new build (`agentHost.build` in its config) and
          # restarts this unit onto it once no hosted agent is busy.
          X-RestartIfChanged = false;
        };
        Service = {
          ExecStart =
            lib.getExe cfg.sidecarPackage
            + lib.optionalString (host.claude != null) " --claude ${lib.escapeShellArg host.claude}"
            + lib.optionalString memory.enable " --launcher ${lib.escapeShellArg launcherPath}";
          Restart = "on-failure";
          # The kernel killing one process in it (a runaway tool, when the
          # agents are not in scopes of their own) must not stop the unit,
          # and every agent with it. systemd's default, stop, did just that.
          OOMPolicy = "continue";
          # systemd-oomd honours this only where it monitors a cgroup the
          # user owns (systemd.resource-control(5)), so it is a hint; the
          # agents' own limits do the work.
          ManagedOOMPreference = "avoid";
        };
        Install.WantedBy = [ "strata.target" ];
      };

      # Every hosted agent's scope, and the limits on all of them together.
      systemd.user.slices.strata-agents = lib.mkIf memory.enable {
        Unit = {
          Description = "strata's hosted agents";
          # Restarting the slice would stop every agent's scope mid-turn; a
          # reload applies new limits to it as it runs.
          X-RestartIfChanged = false;
        };
        Slice = limits memory.total;
      };
      xdg.configFile."strata/agent-launcher" = lib.mkIf memory.enable { source = launcher; };
    })
  ];
}
