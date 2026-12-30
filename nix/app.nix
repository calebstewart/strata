# Strata.app: strata's surfaces on macOS (macos/, #601).
#
# Built with nixpkgs' Swift, so nothing of Apple's need be installed.
{
  lib,
  swiftPackages,
  swift,
  swiftpm,
  # Not the newest: from 27 on, SwiftUI's @State is a macro whose compiler
  # plugin comes only with Apple's own tools.
  apple-sdk_26,
  rcodesign,
}:
swiftPackages.stdenv.mkDerivation {
  pname = "strata-app";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../macos/Package.swift
      ../macos/Info.plist
      ../macos/Sources
      ../macos/Tests
      ../assets/strata.svg
      # What marks up a design in its page: the same file as on Linux.
      ../shell/design/annotator.js
      # What the tests show a design's viewer.
      ../nix/tests/design-page
      ../sidecar/strata_sidecar/design.py
    ];
  };

  sourceRoot = "source/macos";

  nativeBuildInputs = [
    swift
    swiftpm
    rcodesign
  ];
  buildInputs = [ apple-sdk_26 ];

  # Swift brings a newer SDK along, whose setup hook wins otherwise.
  postConfigure = ''
    export HOME=$TMPDIR
    export DEVELOPER_DIR=${apple-sdk_26}
    export SDKROOT=${apple-sdk_26.sdkroot}
  '';

  # The linker wrapper would record nixpkgs' default SDK (14), for which
  # macOS keeps an app to its older look.
  buildPhase = ''
    runHook preBuild
    swift build -c release --disable-sandbox \
      -Xlinker -platform_version -Xlinker macos \
      -Xlinker 26.0 -Xlinker ${apple-sdk_26.version}
    runHook postBuild
  '';

  doCheck = true;
  # The tests use Swift Testing. XCTest is not there without Xcode.
  checkPhase = ''
    runHook preCheck
    swift test --disable-sandbox --disable-xctest
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    contents=$out/Applications/Strata.app/Contents
    install -Dm755 .build/release/Strata $contents/MacOS/Strata
    install -Dm644 Info.plist $contents/Info.plist
    install -Dm644 ../assets/strata.svg $contents/Resources/strata.svg
    install -Dm644 ../shell/design/annotator.js $contents/Resources/annotator.js
    runHook postInstall
  '';

  # The linker signs only the program, and macOS lets an app send
  # notifications only once its bundle is signed. Last: changing the program
  # breaks its signature.
  postFixup = ''
    rcodesign sign $out/Applications/Strata.app
  '';

  meta = {
    description = "strata's surfaces on macOS";
    homepage = "https://github.com/calebstewart/strata";
    platforms = [ "aarch64-darwin" ];
  };
}
