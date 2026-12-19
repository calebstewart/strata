{
  lib,
  rustPlatform,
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

  meta = {
    description = "Daemon (strata-core) and CLI (strata) for the strata desktop";
    homepage = "https://github.com/calebstewart/strata";
    platforms = lib.platforms.linux;
    mainProgram = "strata";
  };
}
