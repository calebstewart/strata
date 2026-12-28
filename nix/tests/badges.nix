# App badges (#561): shell/badges.js, which StatusSegments, TabStrip, the
# overlay's AppsSection and the palette draw from, under qmltestrunner,
# offscreen: no window opens, no Quickshell runs, and no strata-core is
# asked. The parts are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-badges-test"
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
    mkdir -p t/tests
    cp ${shell}/share/strata/shell/badges.js t/
    cp ${./badges.qml} t/tests/tst_badges.qml
    qmltestrunner -input t/tests
    touch $out
  ''
