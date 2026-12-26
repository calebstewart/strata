# The palette's power actions asking apps first (#290; shell/palette/
# ending.js, which Palette.qml shows on the confirm row) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks which actions ask, which apps hold off suspend and shutting down,
# what the row says and what "anyway" runs, for synthetic holders.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-ending-test"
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
    cp ${shell}/share/strata/shell/palette/ending.js t/palette/
    cp ${./palette-ending.qml} t/tests/tst_palette_ending.qml
    qmltestrunner -input t/tests
    touch $out
  ''
