# strata's docs site (site/), built from README.md and docs/ at build time.
#
#   nix build .#docs-site      # the site, in result/
#
# Nothing generated is committed: site/stage.py writes Zola's content/ from
# docs/*.md into the build directory, the theme CSS comes from nix/theme.nix
# (mkThemeCss), the fonts from nixpkgs, made into woff2, and PNGs of the
# logo (assets/strata.svg) for social cards and Apple touch icons. The GitHub
# Pages workflow uploads $out as it is. Every URL is under base_url's
# /strata, and the build fails if any page links root-absolute.
#
# For a local preview, stage it and serve it with Zola's own server:
#
#   nix develop -c python3 site/stage.py --repo . --out /tmp/strata-site
#   (cd /tmp/strata-site && zola serve)   # also needs theme.css and fonts
{
  lib,
  stdenvNoCC,
  writeText,
  cacert,
  zola,
  python3,
  woff2,
  librsvg,
  inter,
  jetbrains-mono,
  # The commit, for the footer and for links into the repository.
  rev ? "main",
}:
let
  theme = import ./theme.nix { inherit lib; };
  themeCss = writeText "strata-theme.css" (theme.mkThemeCss { palette = theme.defaultPalette; });
in
stdenvNoCC.mkDerivation {
  pname = "strata-docs-site";
  version = "0";

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../README.md
      ../docs
      ../site
      ../assets
      # Links from the docs into the code go to GitHub, but the stage step
      # checks the target exists first.
      ../crates
      ../shell
    ];
  };

  # Zola builds an HTTP client at start-up (for load_data, which the site
  # does not use) and panics without a CA bundle. Nothing is fetched.
  SSL_CERT_FILE = "${cacert}/etc/ssl/certs/ca-bundle.crt";

  nativeBuildInputs = [
    zola
    python3
    woff2
    librsvg
  ];

  buildPhase = ''
    runHook preBuild

    python3 site/stage.py --repo . --out build --rev ${lib.escapeShellArg rev}

    cp ${themeCss} build/static/theme.css
    mkdir -p build/static/fonts
    cp ${inter}/share/fonts/truetype/InterVariable.ttf build/static/fonts/
    cp '${jetbrains-mono}/share/fonts/truetype/JetBrainsMono[wght].ttf' build/static/fonts/JetBrainsMono.ttf
    for f in build/static/fonts/*.ttf; do
      woff2_compress "$f" >/dev/null
      rm "$f"
    done

    # Link previews and iOS home screens want PNG, not SVG.
    rsvg-convert -w 512 -h 512 assets/strata.svg -o build/static/strata.png
    rsvg-convert -w 180 -h 180 assets/strata.svg -o build/static/apple-touch-icon.png

    (cd build && zola build --output-dir ../public)

    runHook postBuild
  '';

  # The site is served at /strata: a root-absolute URL anywhere else would
  # point outside it.
  doCheck = true;
  checkPhase = ''
    runHook preCheck
    if grep -rnoE '(href|src)="/[^/]' public --include='*.html' | grep -v '="/strata/'; then
      echo "these pages link root-absolute outside /strata"
      exit 1
    fi
    test -f public/index.html -a -f public/404.html -a -f public/theme.css \
      -a -f public/strata-favicon.svg -a -f public/strata.png
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    cp -r public $out
    runHook postInstall
  '';
}
