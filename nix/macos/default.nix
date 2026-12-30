# The flake's outputs for macOS (#601).
{
  self,
  pkgs,
  home-manager,
  formatter,
  homeModule,
  lib ? pkgs.lib,
}:
let
  strata = pkgs.callPackage ../package.nix {
    rev = self.shortRev or self.dirtyShortRev or null;
  };
  strata-sidecar = pkgs.callPackage ../sidecar.nix { };
  strata-app = pkgs.callPackage ../app.nix { };

  home =
    module:
    home-manager.lib.homeManagerConfiguration {
      inherit pkgs;
      modules = [
        homeModule
        module
        {
          home = {
            username = "test";
            homeDirectory = "/Users/test";
            stateVersion = "25.11";
          };
          programs.strata.enable = true;
        }
      ];
    };
in
{
  packages = {
    inherit strata strata-app strata-sidecar;
    default = strata;
  };

  formatter = formatter pkgs;

  checks = {
    inherit strata strata-app strata-sidecar;
    strata-tests = pkgs.callPackage ../package.nix { testsOnly = true; };

    # A full home configuration with strata enabled.
    hm-darwin = (home { }).activationPackage;

    # The same with the agent host.
    hm-darwin-agents =
      let
        made = home {
          programs.strata.agents.host = {
            enable = true;
            claude = "/Users/test/.local/bin/claude";
          };
        };
        daemon = lib.last made.config.launchd.agents.strata-core.config.ProgramArguments;
      in
      pkgs.runCommand "hm-darwin-agents" { nativeBuildInputs = [ pkgs.jq ]; } ''
        test -e ${made.activationPackage}
        jq -e '.agentsKeepAwake == {"enable": true, "maxHours": 4}' ${daemon}
        touch $out
      '';

    # The keys Strata.app holds: every enabled one, under any name, and one
    # AeroSpace would hold too is refused.
    hm-darwin-app =
      let
        made = module: home module;
        config = module: lib.last (made module).config.launchd.agents.strata-app.config.ProgramArguments;
        default = made { };
        rebound = config {
          programs.strata.binds = {
            palette.enable = false;
            clipboard.enable = false;
            agent-window.enable = false;
            inbox.enable = false;
            overlay.enable = false;
            mine = {
              key = "d";
              app = "palette";
            };
          };
        };
        plain = config {
          programs.strata.macos = {
            statusLine.enable = false;
            hideMenuBar = false;
          };
          programs.strata.overlay.holdDelay = 300;
        };
        dock = module: (home module).config.targets.darwin.defaults."com.apple.dock".autohide;
        refused = module: !(builtins.tryEval (made module).activationPackage.drvPath).success;
        # Without a history its key is AeroSpace's to use.
        forgetful = made {
          programs.strata.clipboard.history = false;
          programs.aerospace.settings.mode.main.binding.alt-v = "layout tiling";
        };
        off = made {
          programs.strata.macos.app.enable = false;
          programs.strata.binds.palette.mods = [ "SUPER" ];
        };
        repurposed = made {
          programs.strata.binds.palette = {
            app = null;
            aerospace = "close";
          };
        };
      in
      assert !(default.config.programs.aerospace.settings.mode.main.binding ? alt-space);
      assert repurposed.config.programs.aerospace.settings.mode.main.binding.alt-space == "close";
      assert !refused { };
      assert (builtins.tryEval forgetful.activationPackage.drvPath).success;
      assert refused { programs.aerospace.settings.mode.main.binding.alt-v = "layout tiling"; };
      assert dock { };
      assert !dock { targets.darwin.defaults."com.apple.dock".autohide = false; };
      assert dock { programs.strata.macos.hideDock = false; } == null;
      assert !(off.config.launchd.agents ? strata-app);
      assert (builtins.tryEval off.activationPackage.drvPath).success;
      assert refused {
        programs.strata.binds.palette.mods = [
          "ALT"
          "SHIFT"
        ];
        programs.aerospace.settings.mode.main.binding.shift-alt-space = "layout tiling";
      };
      assert refused { programs.strata.binds.palette.aerospace = "close"; };
      assert refused {
        programs.strata.aerospace.enable = false;
        programs.strata.binds.mine = {
          key = "space";
          app = "palette";
        };
      };
      assert refused {
        programs.strata.macos.app.enable = false;
        programs.strata.binds.mine = {
          key = "d";
          app = "palette";
        };
      };
      pkgs.runCommand "hm-darwin-app" { nativeBuildInputs = [ pkgs.jq ]; } ''
        jq -e '.binds == [
          {"app": "agents", "key": "a", "mods": ["ALT", "SHIFT"]},
          {"app": "clipboard", "key": "v", "mods": ["ALT"]},
          {"app": "inbox", "key": "a", "mods": ["ALT"]},
          {"app": "overlay", "key": "backtick", "mods": ["ALT"]},
          {"app": "palette", "key": "space", "mods": ["ALT"]}
        ]' ${config { }}
        jq -e '.overlayHoldDelay == 0' ${config { }}
        jq -e '.overlayHoldDelay == 300' ${plain}
        jq -e '.clipboard | .enabled and .maxEntries == 100 and (.excludeApps | index("com.apple.Passwords") != null)' ${config { }}
        jq -e '.statusLine and .hideMenuBar and (.theme.attention | length == 6)' ${config { }}
        jq -e '(.statusLine or .hideMenuBar) | not' ${plain}
        jq -e '.binds == [{"app": "palette", "key": "d", "mods": ["ALT"]}]' ${rebound}
        jq -e '.theme | .dark and ([.surface, .muted, .ok, .warn, .syntaxKeyword] | all(test("^[0-9a-f]{6}$"))) and (.projects | length > 0)' ${config { }}
        touch $out
      '';

    # The spaces' keys, callbacks and apps.
    hm-darwin-spaces =
      let
        refused =
          spaces:
          !(builtins.tryEval (home { programs.strata.spaces = spaces; }).activationPackage.drvPath).success;
        settings = made: made.config.programs.aerospace.settings;
        toggle = name: "exec-and-forget ${strata}/bin/strata call space.toggle '{\"name\":\"${name}\"}'";
        rule = id: space: {
          "if".app-id = id;
          run = [ "move-node-to-workspace special:${space}" ];
        };
        default = home { };
        own = {
          "if".app-id = "com.apple.finder";
          run = [ "layout floating" ];
        };
        made = home {
          programs.aerospace.settings.on-window-detected = [ own ];
          programs.strata.spaces = {
            comms.apps = {
              slack.appId = "com.tinyspeck.slackmacgap";
              signal = {
                appId = "org.whispersystems.signal-desktop";
                autostart = false;
              };
            };
            comms.classes = [ "com.apple.MobileSMS" ];
            research.startOnToggle = false;
            custom.notes = {
              key = "B";
              apps.notes.appId = "com.apple.Notes";
            };
          };
        };
        daemon = lib.last made.config.launchd.agents.strata-core.config.ProgramArguments;
        without = home {
          programs.strata.spaces = {
            comms.enable = false;
            research.enable = false;
          };
        };
      in
      assert (settings default).mode.main.binding.alt-c == toggle "comms";
      assert (settings default).on-window-detected == [ (rule "com.google.Chrome" "research") ];
      assert !(default.config.launchd.agents ? strata-spaces);
      assert (settings made).mode.main.binding.alt-b == toggle "notes";
      assert
        (settings made).on-window-detected == [
          own
          (rule "org.whispersystems.signal-desktop" "comms")
          (rule "com.tinyspeck.slackmacgap" "comms")
          (rule "com.apple.MobileSMS" "comms")
          (rule "com.google.Chrome" "research")
          (rule "com.apple.Notes" "notes")
        ];
      assert
        lib.drop 4 made.config.launchd.agents.strata-spaces.config.ProgramArguments == [
          "com.tinyspeck.slackmacgap"
          "com.apple.Notes"
        ];
      assert !(settings without ? on-window-detected);
      assert !((settings without).mode.main.binding ? alt-r);
      # The name alone is no bundle identifier.
      assert refused { comms.apps.slack = "slack"; };
      assert refused { comms.classes = [ "com.google.Chrome" ]; };
      assert refused { custom.media = { }; };
      pkgs.runCommand "hm-darwin-spaces" { nativeBuildInputs = [ pkgs.jq ]; } ''
        test -e ${made.activationPackage}
        jq -e '.spaces == {
          "comms": {"apps": ["org.whispersystems.signal-desktop", "com.tinyspeck.slackmacgap"]},
          "notes": {"apps": ["com.apple.Notes"]},
          "research": {"apps": []}
        }' ${daemon}
        grep -A2 on-window-detected ${made.activationPackage}/home-files/.aerospace.toml
        touch $out
      '';

    # AeroSpace as strata sets it up, and a user's own settings beside that.
    hm-darwin-aerospace =
      let
        settings = module: (home module).config.programs.aerospace.settings;
        made = home { };
        default = made.config.programs.aerospace.settings;
        keys = default.mode.main.binding;
        kept = settings {
          programs.aerospace.settings = {
            gaps.inner.horizontal = 5;
            gaps.outer.top = 8;
            exec-on-workspace-change = [ "mine" ];
            workspace-to-monitor-force-assignment."2" = "main";
            mode.main.binding.alt-h = "focus-monitor left";
          };
          programs.strata.binds = {
            previous-project.mods = [
              "SHIFT"
              "ALT"
            ];
            move-to-previous-project.enable = false;
            mine = {
              key = "tab";
              aerospace = "close";
            };
            close-window.enable = false;
          };
        };
        unlined = settings { programs.strata.macos.statusLine.enable = false; };
        keyless = settings { programs.strata.keymap.enable = false; };
        off = home { programs.strata.aerospace.enable = false; };
        refused = home { programs.aerospace.enable = false; };
        previous = "exec-and-forget ${strata}/bin/strata project previous";
        spaces = module: (home module).config.targets.darwin.defaults."com.apple.spaces".spans-displays;
      in
      assert made.config.launchd.agents.aerospace.enable;
      assert
        default.exec-on-workspace-change == [
          "${strata}/bin/strata"
          "call"
          "wm.changed"
        ];
      assert default.gaps.outer.top == 3;
      assert
        default.workspace-to-monitor-force-assignment == {
          "1" = "main";
          "2" = [
            "secondary"
            "main"
          ];
        };
      assert !(keys ? alt-1) && !(keys ? alt-shift-1);
      assert keys.alt-shift-tab == "exec-and-forget ${strata}/bin/strata window to-previous";
      assert keys.alt-tab == previous;
      assert keys.alt-shift-l == "move --boundaries all-monitors-outer-frame right";
      assert
        default.mode.service.binding.r == [
          "flatten-workspace-tree"
          "mode main"
        ];
      assert !(unlined ? gaps);
      assert kept.gaps.inner.horizontal == 5 && kept.gaps.outer.top == 8;
      assert kept.exec-on-workspace-change == [ "mine" ];
      assert kept.workspace-to-monitor-force-assignment."2" == "main";
      assert kept.workspace-to-monitor-force-assignment."1" == "main";
      assert kept.mode.main.binding.alt-h == "focus-monitor left";
      assert kept.mode.main.binding.alt-tab == "close";
      assert kept.mode.main.binding.alt-shift-tab == previous;
      assert !(kept.mode.main.binding ? alt-q);
      assert keyless.mode == { main.binding = { }; };
      assert !off.config.programs.aerospace.enable;
      assert (builtins.tryEval off.activationPackage.drvPath).success;
      assert !(builtins.tryEval refused.activationPackage.drvPath).success;
      assert !spaces { };
      assert spaces { targets.darwin.defaults."com.apple.spaces".spans-displays = true; };
      pkgs.runCommand "hm-darwin-aerospace" { } ''
        test -e ${made.activationPackage}
        touch $out
      '';
  };

  devShells.default = pkgs.mkShell {
    name = "strata";
    inputsFrom = [ strata ];
    packages = with pkgs; [
      cargo
      rustc
      clippy
      rustfmt
      rust-analyzer
      cargo-nextest
      (formatter pkgs)
    ];
  };
}
