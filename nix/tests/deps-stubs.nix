# The deps derivation's stub removal (#575, nix/deps-drop-stubs.sh) over a
# fixture target/ in each of cargo's build-dir layouts: before 1.100
# (.fingerprint/<name>-<hash>) and from 1.100 (build/<name>/<hash>). The
# stubs' units and the profile's uplifted files go; other crates' units,
# build-script outputs included, stay.
{ pkgs }:
pkgs.runCommand "deps-stubs" { nativeBuildInputs = [ pkgs.findutils ]; } ''
  set -eu
  h=0123456789abcdef
  g=fedcba9876543210

  mk() { mkdir -p "$(dirname "$1")"; touch "$1"; }
  gone() { if [ -e "$1" ]; then echo "FAIL: still there: $1"; exit 1; fi; }
  kept() { if [ ! -e "$1" ]; then echo "FAIL: removed: $1"; exit 1; fi; }

  # Before cargo 1.100, for each profile dir.
  old=$PWD/old
  for p in release x86_64-unknown-linux-gnu/release nix-check x86_64-unknown-linux-gnu/nix-check; do
    d=$old/$p
    mk $d/.fingerprint/strata-ipc-$h/lib-strata_ipc
    mk $d/.fingerprint/strata-$h/bin-strata
    mk $d/.fingerprint/strata-ipc-extra-$h/lib-strata_ipc_extra
    mk $d/.fingerprint/serde-$h/lib-serde
    mk $d/build/serde-$g/out/private.rs
    mk $d/deps/libserde-$h.rlib
    mk $d/libstrata_ipc.rlib
    mk $d/strata
  done
  mk $old/CACHEDIR.TAG

  # From cargo 1.100.
  new=$PWD/new
  for p in release x86_64-unknown-linux-gnu/release nix-check x86_64-unknown-linux-gnu/nix-check; do
    d=$new/$p
    mk $d/build/strata-ipc/$h/fingerprint/lib-strata_ipc
    mk $d/build/strata-ipc/$h/out/libstrata_ipc-$h.rlib
    mk $d/build/strata/$h/fingerprint/bin-strata
    mk $d/build/strata-ipc-extra/$h/fingerprint/lib-strata_ipc_extra
    mk $d/build/serde/$h/fingerprint/lib-serde
    mk $d/build/serde/$h/out/libserde-$h.rlib
    mk $d/build/serde/$g/out/private.rs
    mk $d/libstrata_ipc.rlib
    mk $d/strata
  done
  mk $new/CACHEDIR.TAG

  bash ${../deps-drop-stubs.sh} $old strata-ipc strata
  bash ${../deps-drop-stubs.sh} $new strata-ipc strata

  for p in release x86_64-unknown-linux-gnu/release nix-check x86_64-unknown-linux-gnu/nix-check; do
    d=$old/$p
    gone $d/.fingerprint/strata-ipc-$h
    gone $d/.fingerprint/strata-$h
    gone $d/libstrata_ipc.rlib
    gone $d/strata
    kept $d/.fingerprint/strata-ipc-extra-$h/lib-strata_ipc_extra
    kept $d/.fingerprint/serde-$h/lib-serde
    kept $d/build/serde-$g/out/private.rs
    kept $d/deps/libserde-$h.rlib

    d=$new/$p
    gone $d/build/strata-ipc
    gone $d/build/strata
    gone $d/libstrata_ipc.rlib
    gone $d/strata
    kept $d/build/strata-ipc-extra/$h/fingerprint/lib-strata_ipc_extra
    kept $d/build/serde/$h/fingerprint/lib-serde
    kept $d/build/serde/$h/out/libserde-$h.rlib
    kept $d/build/serde/$g/out/private.rs
  done
  kept $old/CACHEDIR.TAG
  kept $new/CACHEDIR.TAG

  touch $out
''
