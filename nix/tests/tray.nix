# The system tray's chips, palette entries and menus (shell/tray/
# tray.js, which BackgroundSection.qml and Palette.qml draw) under qmltestrunner,
# offscreen: no window opens, no Quickshell runs, and no strata-core is asked.
# The parts are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-tray-test"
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
    mkdir -p t/tray t/tests
    cp ${shell}/share/strata/shell/tray/tray.js t/tray/
    cp ${./tray.qml} t/tests/tst_tray.qml
    qmltestrunner -input t/tests
    touch $out
  ''
