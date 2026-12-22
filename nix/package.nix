{
  lib,
  rustPlatform,
  pkg-config,
  sqlite,
  aws-lc,
  dbus,
  git,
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
  nativeBuildInputs = [ pkg-config ];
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

  meta = {
    description = "Daemon (strata-core) and CLI (strata) for the strata desktop";
    homepage = "https://github.com/calebstewart/strata";
    platforms = lib.platforms.linux;
    mainProgram = "strata";
  };
}
