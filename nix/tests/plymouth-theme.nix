# strata's Plymouth theme (nix/plymouth.nix) builds whole: the theme file
# points at its own directory, the script has its constants before its
# logic, and every image the script loads is there, at every scale, at the
# size the tokens give (read from each PNG's header).
{ pkgs }:
let
  theme = import ../theme.nix { inherit (pkgs) lib; };
  splash = pkgs.callPackage ../plymouth.nix { colors = theme.defaultPalette; };
  t = theme.tokens;
  sizes = {
    "background" = "1920x1080";
    "accent" = "1x1";
    "band" = "256x1";
  }
  // pkgs.lib.listToAttrs (
    pkgs.lib.concatMap (
      s:
      let
        field = "${toString (t.size.toast * s)}x${toString (t.size.control * s)}";
        hint = "${toString (t.size.toast * s)}x${toString (16 * s)}";
        dot = "${toString (t.size.dot * s)}x${toString (t.size.dot * s)}";
        at = name: value: {
          name = "${name}-${toString s}";
          inherit value;
        };
      in
      [
        (at "field-normal" field)
        (at "field-checking" field)
        (at "field-error" field)
        (at "hint-prompt" hint)
        (at "hint-checking" hint)
        (at "hint-error" hint)
        (at "dot" dot)
      ]
    ) splash.scales
  );
  expected = pkgs.writeText "sizes" (
    pkgs.lib.concatStrings (pkgs.lib.mapAttrsToList (name: size: "${name} ${size}\n") sizes)
  );
in
pkgs.runCommand "strata-plymouth-theme" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  dir=${splash}/share/plymouth/themes/strata
  grep -qxF "ScriptFile=$dir/strata.script" $dir/strata.plymouth \
    || { echo "strata.plymouth does not name its script"; cat $dir/strata.plymouth; exit 1; }
  grep -qxF "ModuleName=script" $dir/strata.plymouth || { echo "not a script theme"; exit 1; }
  head -1 $dir/strata.script | grep -q mkPlymouth || { echo "the constants are not first"; exit 1; }
  grep -q '^Plymouth.SetRefreshFunction' $dir/strata.script || { echo "no logic after the constants"; exit 1; }

  # Every Image("…") the script loads exists: as named, or with the
  # scale's suffix ("dot" + suffix) at each scale.
  for name in $(grep -o 'Image("[a-z.-]*' $dir/strata.script | cut -d'"' -f2 | sort -u); do
    case $name in
      *.png) test -f "$dir/$name" || { echo "missing $name"; exit 1; } ;;
      *) for s in ${pkgs.lib.concatMapStringsSep " " toString splash.scales}; do
           test -f "$dir/$name-$s.png" || { echo "missing $name-$s.png"; exit 1; }
         done ;;
    esac
  done

  python3 -I - $dir ${expected} <<'PY'
  import struct, sys
  d, expected = sys.argv[1], sys.argv[2]
  bad = []
  for line in open(expected):
      name, size = line.split()
      with open(f"{d}/{name}.png", "rb") as f:
          head = f.read(24)
      w, h = struct.unpack(">II", head[16:24])
      if f"{w}x{h}" != size:
          bad.append(f"{name}.png is {w}x{h}, not {size}")
  if bad:
      sys.exit("\n".join(bad))
  PY
  touch $out
''
