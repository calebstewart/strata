# strata's Plymouth theme (programs.strata.plymouth in the NixOS module):
# nix/theme.nix's mkPlymouth gives the SVGs, the script's constants and the
# theme file; this renders the SVGs to PNG and puts the theme where
# boot.plymouth.themePackages looks, share/plymouth/themes/strata. The hint
# lines are set in JetBrains Mono here, at build time, so the initrd carries
# no font.
{
  lib,
  stdenvNoCC,
  writeText,
  makeFontsConf,
  librsvg,
  jetbrains-mono,
  colors,
  reducedMotion ? false,
  scale ? null,
}:
let
  theme = import ./theme.nix { inherit lib; };
  splash = theme.mkPlymouth {
    palette = colors;
    inherit reducedMotion scale;
  };
  images = lib.mapAttrsToList (name: text: {
    inherit name;
    path = writeText name text;
  }) splash.images;
in
stdenvNoCC.mkDerivation {
  pname = "strata-plymouth";
  version = "0";

  dontUnpack = true;

  nativeBuildInputs = [ librsvg ];
  FONTCONFIG_FILE = makeFontsConf { fontDirectories = [ jetbrains-mono ]; };

  constants = splash.constants;
  plymouth = splash.plymouth;
  passAsFile = [
    "constants"
    "plymouth"
  ];

  installPhase = ''
    runHook preInstall

    # fontconfig wants a cache it can write.
    export XDG_CACHE_HOME=$TMPDIR

    dir=$out/share/plymouth/themes/strata
    mkdir -p "$dir"
    ${lib.concatMapStrings (image: ''
      rsvg-convert ${image.path} -o "$dir/${lib.removeSuffix ".svg" image.name}.png"
    '') images}
    cat "$constantsPath" ${./plymouth/strata.script} >"$dir/strata.script"
    substitute "$plymouthPath" "$dir/strata.plymouth" --replace-fail @themeDir@ "$dir"

    runHook postInstall
  '';

  passthru = { inherit (splash) scales; };

  meta = {
    description = "strata's Plymouth boot splash";
    platforms = lib.platforms.linux;
  };
}
