# Hover in the palette's results (shell/palette/PointerGate.qml, which
# Palette.qml's rows ask) under qmltestrunner, offscreen: no Quickshell
# runs. It checks that moving the pointer selects the row under it, and
# that rows re-laid out under a still pointer, as you type, do not take
# the selection off the best match.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-hover-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    mkdir -p t/palette t/tests
    cp ${shell}/share/strata/shell/palette/PointerGate.qml t/palette/
    cp ${./palette-hover.qml} t/tests/tst_palette_hover.qml
    qmltestrunner -input t/tests
    touch $out
  ''
