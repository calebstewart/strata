# The palette's Bluetooth mode (shell/palette/
# bluetooth.js, which Palette.qml ranks and shows) under qmltestrunner,
# offscreen: no window opens, no Quickshell runs, and no strata-core is asked.
# The devices are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-bluetooth-test"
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
    cp ${shell}/share/strata/shell/palette/bluetooth.js t/palette/
    cp ${./palette-bluetooth.qml} t/tests/tst_palette_bluetooth.qml
    qmltestrunner -input t/tests
    touch $out
  ''
