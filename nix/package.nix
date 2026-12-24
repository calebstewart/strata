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
}:
rustPlatform.buildRustPackage {
  pname = "strata";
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

  # The notification server tests run against a private dbus-daemon (and
  # skip themselves without one); the worktree tests against scratch git
  # repositories.
  nativeCheckInputs = [
    dbus
    git
  ];

  # strata-core's portal backend (#286): the frontend finds it by
  # strata.portal (in NIX_XDG_DESKTOP_PORTAL_DIR, via xdg.portal.extraPortals),
  # and the bus activates it through strata-core's user unit, never a second
  # strata-core: dbus-broker uses SystemdService and ignores Exec.
  # `Interfaces` lists what the backend serves (crates/strata-core/src/portal).
  postInstall = ''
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

  meta = {
    description = "Daemon (strata-core) and CLI (strata) for the strata desktop";
    homepage = "https://github.com/calebstewart/strata";
    platforms = lib.platforms.linux;
    mainProgram = "strata";
  };
}
