{
  lib,
  stdenv,
  rustPlatform,
  pkg-config,
  installShellFiles,
  sqlite,
  aws-lc,
  dbus,
  git,
  coreutils,
  # The Rust tests instead of the package: the flake's strata-tests check.
  # The package itself runs none, so a deploy does not wait minutes for
  # them, and `nix flake check` builds the tests beside the package rather
  # than after it.
  testsOnly ? false,
  # The commit it was built from (the flake's short rev), for the system
  # monitor's About view. Only in passthru: the derivation, and so the
  # build, does not change with it.
  rev ? null,
}:
let
  common = {
    version = "0.1.0";

    # An explicit file set rather than lib.cleanSource, which would keep
    # target/ and copy every stray local build into the store.
    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions [
        ../Cargo.toml
        ../Cargo.lock
        ../crates
      ];
    };
    cargoLock.lockFile = ../Cargo.lock;
    passthru = { inherit deps; };

    # strata-core links the system sqlite (rusqlite without "bundled"), so
    # the database library comes from nixpkgs like everything else.
    # rustls' crypto (aws-lc-sys, for the intake orchestrator's GitHub
    # reads) links nixpkgs' AWS-LC too: the cargo hook sets
    # AWS_LC_SYS_USE_SYSTEM, so nothing is built from its vendored source.
    nativeBuildInputs = [
      pkg-config
      installShellFiles
    ];
    buildInputs = [
      sqlite
      aws-lc
    ];
  };

  tests = {
    pname = "strata-tests";

    # With nextest's settings (.config/nextest.toml).
    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions [
        ../Cargo.toml
        ../Cargo.lock
        ../crates
        ../.config/nextest.toml
      ];
    };

    # The tests alone, under cargo-nextest, in Cargo.toml's nix-check
    # profile. Nextest runs each test in its own process: in libtest's one
    # process the run spends most of its time in the kernel, and took 23 s
    # here against nextest's 7 s. The profile has release's semantics (no
    # debug assertions, so the optimised time limits), with the workspace's
    # own crates unoptimised. Their test binaries compile in a fraction of
    # the time and run no slower: the heavy work is in dependencies
    # (syntect, image), which stay optimised.
    dontCargoBuild = true;
    useNextest = true;
    checkType = "nix-check";
    preCheck = useDeps;

    # The notification server tests run against a private dbus-daemon (and
    # skip themselves without one); the worktree tests against scratch git
    # repositories.
    nativeCheckInputs = [ git ] ++ lib.optionals (!macos) [ dbus ];

    dontCargoInstall = true;
    installPhase = ''
      runHook preInstall
      touch $out
      runHook postInstall
    '';
  };

  package = {
    pname = "strata";

    # The flake's strata-tests check runs them (testsOnly).
    doCheck = false;
    preBuild = useDeps;

    # strata-core's portal backend (#286): the frontend finds it by
    # strata.portal (in NIX_XDG_DESKTOP_PORTAL_DIR, via xdg.portal.extraPortals),
    # and the bus activates it through strata-core's user unit, never a second
    # strata-core: dbus-broker uses SystemdService and ignores Exec.
    # `Interfaces` lists what the backend serves (crates/strata-core/src/portal).
    postInstall =
      lib.optionalString (!macos) ''
        install -Dm644 /dev/stdin $out/share/xdg-desktop-portal/portals/strata.portal <<EOF
        [portal]
        DBusName=org.freedesktop.impl.portal.desktop.strata
        Interfaces=org.freedesktop.impl.portal.Settings;org.freedesktop.impl.portal.Inhibit;org.freedesktop.impl.portal.Screenshot;org.freedesktop.impl.portal.Access;org.freedesktop.impl.portal.GlobalShortcuts;org.freedesktop.impl.portal.Background;org.freedesktop.impl.portal.Notification;org.freedesktop.impl.portal.AppChooser;org.freedesktop.impl.portal.FileChooser
        EOF
        install -Dm644 /dev/stdin $out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.strata.service <<EOF
        [D-BUS Service]
        Name=org.freedesktop.impl.portal.desktop.strata
        Exec=${coreutils}/bin/false
        SystemdService=strata-core.service
        EOF
      ''
      # Shell completions for the CLI (#256), from clap: `strata completions`.
      # Made by running the binary just built, so only where it can run.
      + lib.optionalString (stdenv.buildPlatform.canExecute stdenv.hostPlatform) ''
        installShellCompletion --cmd strata \
          --bash <($out/bin/strata completions bash) \
          --zsh <($out/bin/strata completions zsh) \
          --fish <($out/bin/strata completions fish)
      '';

    passthru = { inherit deps rev; };

    meta = {
      description = "Daemon and CLI (strata) for the strata desktop";
      homepage = "https://github.com/calebstewart/strata";
      platforms = lib.platforms.linux ++ lib.platforms.darwin;
      mainProgram = "strata";
    };
  };

  # Each system has its own daemon. The macOS one is tested on Linux too, but
  # not shipped there; the Linux crates do not build on macOS.
  macos = stdenv.hostPlatform.isDarwin;
  macosCrates =
    lib.concatMap
      (crate: [
        "-p"
        crate
      ])
      (
        [
          "strata"
          "strata-core-macos"
        ]
        ++ lib.optionals testsOnly [
          "strata-agents"
          "strata-base"
          "strata-ipc"
        ]
      );
  crates =
    if macos then
      macosCrates
    else
      [ "--workspace" ]
      ++ lib.optionals (!testsOnly) [
        "--exclude"
        "strata-core-macos"
      ];

  # The dependencies' sources, used where they are in the store. Nixpkgs'
  # hook copies them into the build directory, which macOS names differently
  # for every build (there is no sandbox to hide that). Cargo then sees every
  # source a build script watches as gone, and compiles that crate and all
  # that use it again, so `deps` would be of no use. The copy itself takes
  # up to a minute where a virus scanner looks at each of its 16000 files.
  vendored = rustPlatform.importCargoLock common.cargoLock;
  storedSources = lib.optionalAttrs macos {
    # Within the source, so a link, which the hook resolves.
    cargoVendorDir = "cargo-vendor-dir";
    postUnpack = ''
      ln -s ${vendored} "$sourceRoot/cargo-vendor-dir"
    '';
    # The hook's config has it relative to the build directory.
    prePatch = ''
      substituteInPlace ../.cargo/config.toml \
        --replace-fail '"cargo-vendor-dir"' '"${vendored}"'
    '';
  };

  variant =
    common
    // storedSources
    // (if testsOnly then tests else package)
    // {
      cargoBuildFlags = crates;
      cargoTestFlags = crates;
    };

  # The workspace's crates, by directory ("crates/strata-core") and by
  # package name.
  memberDirs = (lib.importTOML ../Cargo.toml).workspace.members;
  memberNames = map (dir: (lib.importTOML (../. + "/${dir}/Cargo.toml")).package.name) memberDirs;

  # The dependencies alone, compiled (#453): this variant's own build over
  # stub sources, with target/ as its output. Its source is the manifests
  # and Cargo.lock, so it is rebuilt when one of those changes and not on a
  # code edit, and the build above starts from its target/ (useDeps) and
  # compiles only the workspace's crates. The same derivation arguments as
  # the real build (inputs, profile, hooks), so cargo sees the same
  # environment and flags and finds every dependency fresh. The package and
  # the tests each have their own: release and nix-check are different
  # profiles, and the tests add dev-dependencies and their features.
  deps = rustPlatform.buildRustPackage (
    variant
    // {
      pname = "${variant.pname}-deps";

      src = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions (
          [
            ../Cargo.toml
            ../Cargo.lock
          ]
          ++ map (dir: ../. + "/${dir}/Cargo.toml") memberDirs
        );
      };

      # Every crate gets an empty library and an empty binary. Which of
      # the two the real crate has does not matter: either one builds all
      # of the crate's dependencies, and installPhase drops what the stubs
      # themselves produced.
      postPatch = ''
        for dir in ${lib.escapeShellArgs memberDirs}; do
          mkdir -p "$dir/src"
          touch "$dir/src/lib.rs"
          echo 'fn main() {}' > "$dir/src/main.rs"
        done
      '';

      # The test binaries (of the stubs) are built, which builds the
      # dev-dependencies, and not run: there are no tests in them.
      cargoTestFlags = crates ++ [ "--no-run" ];
      preBuild = null;
      preCheck = null;
      postInstall = null;

      # target/, without the stub crates, in either of cargo's build-dir
      # layouts (#575): see deps-drop-stubs.sh.
      installPhase = ''
        runHook preInstall
        bash ${./deps-drop-stubs.sh} target ${lib.escapeShellArgs memberNames}
        mv target $out
        runHook postInstall
      '';

      # Nothing to strip or patch in 1-2 GB of rlibs, and nothing may
      # change in them.
      dontFixup = true;

      passthru = { };
      meta = { };
    }
  );

  # Start from the compiled dependencies. Every file gets one time, now:
  # cargo rebuilds a crate whose dependency's output is newer than its
  # own, or whose build script watches a file (in the vendored sources,
  # copied a moment ago) newer than the script's last run, and a plain
  # copy would leave the times in whatever order it wrote the files.
  useDeps = ''
    cp -r --reflink=auto ${deps} target
    chmod -R u+w target
    touch target/.strata-deps
    find target -exec touch -r target/.strata-deps {} +
  '';
in
rustPlatform.buildRustPackage variant
