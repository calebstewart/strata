# Drops the workspace's stub crates from a cargo target/ (#453, #575):
# the deps derivation's installPhase, and the deps-stubs check over
# fixtures of both layouts.
#
#   deps-drop-stubs.sh <target> <member>...
#
# What goes: each stub's fingerprint, so cargo builds the real crate
# whatever the files' times say, and the files cargo copies beside a
# profile's units (the uplifted lib*.rlib and binaries, which the install
# hook would take for the package's). Every other crate's units stay.
#
# Two layouts, under each profile dir (<target>/release,
# <target>/<triple>/release, nix-check alike):
# - cargo before 1.100: a unit's fingerprint in .fingerprint/<name>-<hash>/,
#   its outputs in deps/, build scripts' in build/<name>-<hash>/. No member
#   has a build script, so build/ holds none of theirs.
# - cargo 1.100 on: the fingerprint and the outputs together, in
#   build/<name>/<hash>/{fingerprint,out}.
set -eu

target=$1
shift

# A profile dir is two levels down at most; mindepth keeps <target>'s own
# files (CACHEDIR.TAG) out of it.
find "$target" -mindepth 2 -maxdepth 3 -type d \( -name .fingerprint -o -name build \) |
  while read -r units; do
    find "$(dirname "$units")" -maxdepth 1 -type f -delete
    for name in "$@"; do
      # The old layout's <name>-<hash>, the new one's <name>: the whole
      # entry name, so strata never takes strata-ipc with it.
      find "$units" -mindepth 1 -maxdepth 1 -type d -regextype posix-extended \
        -regex ".*/$name(-[0-9a-f]{16})?" -exec rm -r {} +
    done
  done
