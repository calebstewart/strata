{
  description = "strata: a desktop built around terminals, browser views and agents";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    # Only for checks: the module is evaluated inside a real home-manager
    # configuration. Consumers bring their own home-manager.
    home-manager = {
      url = "github:nix-community/home-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      home-manager,
    }:
    let
      inherit (nixpkgs) lib;

      # Both Framework machines are x86_64; aarch64 costs nothing to keep. No
      # flake-utils: two systems is short enough to spell out.
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      # The same, and `darwin` for macOS.
      withDarwin = darwin: f: forAllSystems f // { aarch64-darwin = darwin; };

      mkPackages = pkgs: {
        strata = pkgs.callPackage ./nix/package.nix {
          rev = self.shortRev or self.dirtyShortRev or null;
        };
        strata-shell = pkgs.callPackage ./nix/shell.nix { };
        strata-lock = pkgs.callPackage ./nix/lock.nix { };
        strata-sidecar = pkgs.callPackage ./nix/sidecar.nix { };
        strata-design = pkgs.callPackage ./nix/design.nix { };
        # The scratch panel's terminal item (programs.strata.scratch.backend).
        strata-qmltermwidget = pkgs.callPackage ./nix/qmltermwidget.nix { };
      };

      formatter =
        pkgs:
        pkgs.nixfmt-tree.override {
          runtimeInputs = [ pkgs.rustfmt ];
          settings.formatter.rustfmt = {
            command = "rustfmt";
            options = [
              "--edition"
              "2021"
            ];
            includes = [ "*.rs" ];
          };
        };

      # The module is a function of `self` (its package defaults are this
      # flake's outputs), and a function has no source position. The wrapper
      # gives it one, so option docs and errors credit this file rather than
      # whichever file imported the module.
      # The docs site (nix/docs-site.nix), for the GitHub Pages workflow.
      # Not in the overlay: consumers have no use for it.
      docsSite =
        pkgs:
        pkgs.callPackage ./nix/docs-site.nix {
          rev = self.shortRev or self.dirtyShortRev or "main";
        };

      homeModule = {
        _file = "${self}/nix/hm-module.nix";
        imports = [ (import ./nix/hm-module.nix { inherit self; }) ];
      };

      nixosModule = {
        _file = "${self}/nix/nixos-module.nix";
        imports = [ ./nix/nixos-module.nix ];
      };

      # `nix run .#affected` (nix/affected.py): the targeted tests for what
      # changed since origin/main, and `--run` to run them. For iterating;
      # CLAUDE.md's full gate still runs before a PR.
      affectedApp =
        pkgs:
        pkgs.writeShellApplication {
          name = "strata-affected";
          runtimeInputs = [
            pkgs.git
            pkgs.python3
          ];
          text = ''
            exec python3 -I ${./nix/affected.py} --system ${pkgs.stdenv.hostPlatform.system} "$@"
          '';
        };

      # strata on macOS (#601): so far the daemon and the CLI.
      darwin = import ./nix/macos {
        inherit
          self
          home-manager
          formatter
          homeModule
          ;
        pkgs = nixpkgs.legacyPackages.aarch64-darwin;
      };
    in
    {
      packages = withDarwin darwin.packages (
        pkgs:
        let
          packages = mkPackages pkgs;
        in
        packages
        // {
          default = packages.strata;
          docs-site = docsSite pkgs;
          # The boot splash, booted, with a screenshot of each stage
          # (nix/tests/plymouth-frames.nix). Not a check: it boots a VM and
          # takes minutes; the frames are for the eye. -hidpi at 2560x1600.
          plymouth-frames = import ./nix/tests/plymouth-frames.nix {
            inherit pkgs nixosModule;
          };
          plymouth-frames-hidpi = import ./nix/tests/plymouth-frames.nix {
            inherit pkgs nixosModule;
            width = 2560;
            height = 1600;
          };
        }
      );

      overlays.default = final: _prev: mkPackages final;

      homeModules.default = homeModule;
      homeManagerModules.default = homeModule;

      # The system half (nix/nixos-module.nix): the battery's charge limit,
      # polkit for the authentication agent, dconf, and xdg.portal.
      nixosModules.default = nixosModule;

      # Pure helpers (base16 palette -> strata colour roles), for consumers
      # that want the same colours elsewhere.
      lib.theme = import ./nix/theme.nix { inherit lib; };

      formatter = withDarwin darwin.formatter formatter;

      apps = forAllSystems (pkgs: {
        affected = {
          type = "app";
          program = lib.getExe (affectedApp pkgs);
          meta.description = "List or run the targeted tests for what changed since origin/main";
        };
      });

      checks = withDarwin darwin.checks (
        pkgs:
        mkPackages pkgs
        // {
          # The docs site builds: every docs link and anchor resolves, each
          # figure's heading exists, and nothing links outside /strata.
          docs-site = docsSite pkgs;

          # Every Rust test (cargo-nextest over the workspace). Its own
          # derivation, in a cheaper profile, so it builds beside the
          # package, which runs none.
          strata-tests = pkgs.callPackage ./nix/package.nix { testsOnly = true; };

          # The deps derivation's stub removal (#575) over fixtures of
          # cargo's two build-dir layouts, before and from 1.100.
          deps-stubs = import ./nix/tests/deps-stubs.nix { inherit pkgs; };

          # The scratch panel's terminal item (scratch.backend = "panel"),
          # offscreen: it loads, runs a program and takes the theme.
          scratch-terminal = import ./nix/tests/scratch-terminal.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
            qmltermwidget = (mkPackages pkgs).strata-qmltermwidget;
          };

          # A full home configuration with strata enabled, in each of
          # home-manager's Hyprland config formats.
          hm-lua = import ./nix/tests/hm.nix {
            inherit pkgs home-manager homeModule;
            configType = "lua";
          };
          hm-hyprlang = import ./nix/tests/hm.nix {
            inherit pkgs home-manager homeModule;
            configType = "hyprlang";
          };

          # strata's Hyprland layout (#442) under a plain Lua with a stub
          # `hl`: kinds, boxes, the slot and the layout messages.
          layout = import ./nix/tests/layout.nix {
            inherit pkgs;
            layout = ./nix/hm/layout.lua;
          };

          # Media ducking (#536): the role sinks notifications.sound.duckMedia
          # writes, in a PipeWire and WirePlumber of the build's own.
          media-ducking = import ./nix/tests/media-ducking.nix { inherit pkgs; };

          # The unplug guard (#567): the WirePlumber script media.pauseOnUnplug
          # writes, in a PipeWire and WirePlumber of the build's own.
          unplug-guard = import ./nix/tests/unplug-guard.nix { inherit pkgs; };

          # strata's Plymouth theme builds whole: its files, and each image
          # at each scale at the tokens' size.
          plymouth-theme = import ./nix/tests/plymouth-theme.nix { inherit pkgs; };

          # A NixOS configuration with a charge limit: the hwdb entry.
          nixos-module = import ./nix/tests/nixos-module.nix {
            inherit pkgs nixpkgs nixosModule;
          };

          # The reply box's highlighting and slash-command and file popup,
          # offscreen.
          composer = import ./nix/tests/composer.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # An agent's conversation: following the end, and tool calls
          # built only when opened, offscreen.
          conversation = import ./nix/tests/conversation.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The agent window's project tab: the tab, the blank tab, the
          # proposal card and a brief from intake, offscreen.
          intake-tab = import ./nix/tests/intake-tab.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The design and review notes a sent prompt carried, as cards,
          # offscreen.
          prompt-notes = import ./nix/tests/prompt-notes.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Replies a session ended without taking, back in the reply box.
          unsent = import ./nix/tests/unsent.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # What project intake waits on you for, in the inbox.
          inbox-intake = import ./nix/tests/inbox-intake.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Review notes on diff lines in Changes: placing, the line
          # cursor, the editor and its calls, offscreen.
          review-notes = import ./nix/tests/review-notes.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The notification centre's grouping and folding, offscreen.
          notification-centre = import ./nix/tests/notification-centre.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's agent picker for a screenshot's Send to…: what
          # it lists, in what order, and what it preselects, offscreen.
          send-picker = import ./nix/tests/send-picker.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's screen-share picker: what it lists, grouped how,
          # and what it preselects, offscreen.
          share-picker = import ./nix/tests/share-picker.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's Open with… (#294): which apps, in what order,
          # what is preselected and answered, offscreen.
          app-chooser = import ./nix/tests/app-chooser.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's file chooser (#299): paths, places, rows, the
          # strip and the answers, offscreen.
          file-chooser = import ./nix/tests/file-chooser.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's "<project> opens with…" (#365): rows, ticking,
          # what is saved, offscreen.
          first-open = import ./nix/tests/first-open.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Portal dialogs in the shell: which are taken, which answered
          # 2, each once, offscreen.
          portal-dialogs = import ./nix/tests/portal-dialogs.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The polkit card (#359): shown once, Enter only once armed, the
          # field emptied as it is sent, Esc cancels, the lock and the
          # portal card make it wait, offscreen.
          polkit-card = import ./nix/tests/polkit-card.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The Bluetooth pairing card (#438): shown once and never while
          # locked, Enter only once armed, a PIN sent once valid, Esc
          # cancels, it waits behind the polkit and portal cards, offscreen.
          pair-card = import ./nix/tests/pair-card.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The Access card (#291): Enter only once armed, Esc denies, Tab
          # to Deny, choices sent, one dialog at a time, offscreen.
          access-card = import ./nix/tests/access-card.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's agent sessions, system toggles and the desktop
          # apps' actions: which are listed, where they go and what they say they will do, offscreen.
          palette-entries = import ./nix/tests/palette-entries.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Timers and alarms (#436): what the palette reads from `timer
          # 10m tea` and `alarm 7:30`, and the tile's countdown, offscreen.
          timers = import ./nix/tests/timers.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The agenda under the overlay's clock (#261): which rows fit,
          # past events dropped, "+N more" and the status line, offscreen.
          agenda = import ./nix/tests/agenda.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The desktop widgets (#403): when a workspace is empty, which
          # widgets show and how they split into columns, offscreen.
          desktop = import ./nix/tests/desktop.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The desktop's cards for synthetic parts: which load, where the
          # columns put them, the system card's watch, offscreen.
          desktop-view = import ./nix/tests/desktop-view.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's power actions asking apps first (#290): which
          # ask, who holds off suspend, what the confirm row says, offscreen.
          palette-ending = import ./nix/tests/palette-ending.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };
          palette-hover = import ./nix/tests/palette-hover.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The system monitor's logic (#397): history, the process list's
          # sort and filter, the kill bar's text, offscreen.
          sysmon = import ./nix/tests/sysmon.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The system monitor's cards, rows and kill bar, offscreen.
          sysmon-view = import ./nix/tests/sysmon-view.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's clipboard history rows and preview footer,
          # offscreen.
          palette-clips = import ./nix/tests/palette-clips.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's Wi-Fi rows and secret prompts (#432), offscreen.
          palette-wifi = import ./nix/tests/palette-wifi.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's design list rows, offscreen.
          palette-designs = import ./nix/tests/palette-designs.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's Bluetooth pairing rows (#438): the order, what
          # each row says while pairing or after a failure, offscreen.
          palette-bluetooth = import ./nix/tests/palette-bluetooth.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Removable drives (#435): the palette's rows, the shade's chips
          # and where a passphrase request is answered, offscreen.
          palette-drives = import ./nix/tests/palette-drives.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's Permissions rows, keys and notes, offscreen.
          palette-permissions = import ./nix/tests/palette-permissions.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's rows for apps' commands (#524), offscreen.
          palette-commands = import ./nix/tests/palette-commands.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's list of every badge (#563): its rows and keys,
          # offscreen.
          palette-badges = import ./nix/tests/palette-badges.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # App badges' logic (#561): who needs you, the Apps box's chips,
          # the palette's pills, offscreen.
          badges = import ./nix/tests/badges.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The tray's chips, palette entries and menu rows (#343), offscreen.
          tray = import ./nix/tests/tray.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The palette's conversation search rows, offscreen.
          palette-conversations = import ./nix/tests/palette-conversations.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The agent window's status strip and task lines, offscreen.
          status-strip = import ./nix/tests/status-strip.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Remote access's setup dialog: others in the bot's server are
          # listed and confirmed exactly as shown, offscreen.
          remote-setup = import ./nix/tests/remote-setup.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The "Delete…" confirm wakes up once it can say what is lost
          # (#178), offscreen.
          delete-confirm = import ./nix/tests/delete-confirm.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Closed sessions on the + new tab (#234): what is left of each,
          # titles as plain text, and Reopen and Discard…, offscreen.
          closed-sessions = import ./nix/tests/closed-sessions.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The agent host's chip: quiet while stale, red once a restart
          # failed, folding, and its popover, offscreen.
          host-chip = import ./nix/tests/host-chip.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Code blocks coloured by syntax, and copied exactly, offscreen.
          syntax = import ./nix/tests/syntax.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Web addresses found in text, marked while Ctrl is held, and
          # found under a point, offscreen.
          links = import ./nix/tests/links.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The overlay tab strip's hovered project, offscreen.
          tab-strip = import ./nix/tests/tab-strip.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # When the overlay is up: the hold delay, the drag grace, the
          # pinned shade and the safety timeout, offscreen.
          overlay-state = import ./nix/tests/overlay-state.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The lock screen's unlock wait: never early, once, cancellable,
          # and immediate in safe mode, offscreen.
          lock-unlock = import ./nix/tests/lock-unlock.nix {
            inherit pkgs;
            lock = (mkPackages pkgs).strata-lock;
          };

          # The same pill on the lock screen (#276): only on the picked
          # screen, offscreen, and the shared files in the lock package.
          lock-osd = import ./nix/tests/lock-osd.nix {
            inherit pkgs;
            lock = (mkPackages pkgs).strata-lock;
          };

          # The lock screen's agenda (#377): what it keeps of calendar.lock
          # at each level and the rows it draws, offscreen.
          lock-agenda = import ./nix/tests/lock-agenda.nix {
            inherit pkgs;
            lock = (mkPackages pkgs).strata-lock;
          };

          # The volume and brightness pill: when it shows and what it
          # draws, offscreen.
          # The slot badge's count, Hyprland's answers and its fade
          # (#442), offscreen.
          slot-badge = import ./nix/tests/slot-badge.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          osd = import ./nix/tests/osd.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          keys-osd = import ./nix/tests/keys-osd.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # Focus mode in the overlay's Notifications box, offscreen.
          overlay-focus = import ./nix/tests/overlay-focus.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # The overlay's system tiles in every display state, offscreen.
          system-tiles = import ./nix/tests/system-tiles.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # An expanded tool call: code fields and Read output coloured by
          # syntax, and copied exactly, offscreen.
          tool-detail = import ./nix/tests/tool-detail.nix {
            inherit pkgs;
            shell = (mkPackages pkgs).strata-shell;
          };

          # A design's browser reads no local file and keeps nothing
          # across Allow or between designs, and its annotator anchors
          # notes, finds them again and takes none from the page,
          # offscreen.
          design-page = import ./nix/tests/design-page.nix {
            inherit pkgs;
            design = (mkPackages pkgs).strata-design;
            guidance = ./sidecar/strata_sidecar/design.py;
          };

          # Every QML file takes its sizes, fonts, radii and durations from
          # the generated Theme (nix/theme.nix), so none may spell one out.
          # The second pattern catches a bare pixel literal (above 1, so
          # spacers and `spacing: 0` pass) on a geometry property, the
          # likely slip now that `* Theme.scale` is itself forbidden.
          qml-tokens = pkgs.runCommand "strata-qml-tokens" { } ''
            status=0
            grep -rnE \
              -e 'pixelSize|font\.family|"monospace"|Theme\.scale|(duration|radius): *[0-9]|format(Time|Date|DateTime)\([^,]*, *"' \
              -e '(^|[^A-Za-z])(x|y|width|height|implicitWidth|implicitHeight|spacing|rowSpacing|columnSpacing|padding|[a-z]+Padding|margins|[a-z]+Margin|top|right|bottom|left|letterSpacing): *-?([2-9]|[1-9][0-9]+)(\.[0-9]+)? *;? *(//.*)?$' \
              ${./shell} || status=$?
            case $status in
              0)
                echo "these QML lines hardcode a size, font, radius, duration or format; use Theme tokens"
                exit 1
                ;;
              1) touch $out ;;
              *) exit "$status" ;;
            esac
          '';

          # nix/affected.py maps changed files to the tests it names: fixed
          # cases, read from this tree's flake.nix and nix/tests, so a renamed
          # check or a reformatted checks block shows up here.
          affected =
            pkgs.runCommand "strata-affected-test"
              {
                nativeBuildInputs = [ (affectedApp pkgs) ];
                src = lib.fileset.toSource {
                  root = ./.;
                  fileset = lib.fileset.unions [
                    ./flake.nix
                    ./nix/tests
                    ./sidecar/tests
                  ];
                };
              }
              ''
                run() { strata-affected --root "$src" --files "$@"; }
                expect() {
                  local want=$1 out
                  shift
                  out=$(run "$@")
                  grep -qF -- "$want" <<<"$out" \
                    || { echo "strata-affected $*: no \"$want\" in"; echo "$out"; exit 1; }
                }
                refuse() {
                  local unwanted=$1 out
                  shift
                  out=$(run "$@")
                  if grep -qF -- "$unwanted" <<<"$out"; then
                    echo "strata-affected $*: \"$unwanted\" in"; echo "$out"; exit 1
                  fi
                }
                sys=${pkgs.stdenv.hostPlatform.system}
                expect ".#checks.$sys.composer" shell/agents/Composer.qml
                expect ".#checks.$sys.qml-tokens" shell/agents/Composer.qml
                refuse "hm-lua" shell/lock/Auth.qml
                expect "no offscreen test copies shell/lock/Auth.qml" shell/lock/Auth.qml
                expect ".#checks.$sys.lock-osd" shell/osd/OsdPill.qml
                expect ".#checks.$sys.conversation" nix/tests/conversation.qml
                expect ".#checks.$sys.design-page" nix/tests/design-page/app.js
                expect ".#checks.$sys.design-page" sidecar/strata_sidecar/design.py
                expect "python -m unittest tests.test_design" sidecar/strata_sidecar/design.py
                expect "package(strata-core) & (test(/^attention::/) | test(/^notifications::/))" \
                  crates/strata-core/src/attention/turns.rs crates/strata-core/src/notifications/sound.rs
                expect "package(strata-agents)" crates/strata-agents/src/worktree.rs
                expect "cargo nextest run --workspace" crates/strata-base/src/state.rs
                expect "cargo nextest run --workspace" crates/strata-ipc/src/lib.rs
                expect ".#checks.$sys.hm-lua" nix/hm/portals.nix
                refuse "hm-hyprlang" nix/hm/portals.nix
                expect ".#checks.$sys.hm-hyprlang" nix/hm/hyprland.nix
                expect ".#checks.$sys.docs-site" docs/agents.md
                expect ".#checks.$sys.media-ducking" nix/media-roles.nix
                expect ".#checks.$sys.unplug-guard" nix/unplug-guard.lua
                expect "run the full gate" flake.nix
                expect "Only the full gate covers" .github/workflows/pages.yml
                touch $out
              '';

          # treefmt --ci fails on any file its formatters would change. The
          # tree root is explicit: there is no git checkout in the sandbox.
          formatting =
            pkgs.runCommand "strata-formatting"
              {
                nativeBuildInputs = [ (formatter pkgs) ];
              }
              ''
                cp -r ${self} src
                chmod -R u+w src
                cd src
                treefmt --ci --walk filesystem --tree-root "$PWD"
                touch $out
              '';
        }
      );

      devShells = withDarwin darwin.devShells (
        pkgs:
        let
          packages = mkPackages pkgs;
        in
        {
          default = pkgs.mkShell {
            name = "strata";

            inputsFrom = [ packages.strata ];

            packages = with pkgs; [
              cargo
              rustc
              clippy
              rustfmt
              rust-analyzer
              # The tests, each in its own process: `cargo nextest run`.
              cargo-nextest
              quickshell
              # The sidecar's tests: `python -m unittest` in sidecar/.
              (python3.withPackages (ps: [ ps.claude-agent-sdk ]))
              (formatter pkgs)
            ];
          };
        }
      );
    };
}
