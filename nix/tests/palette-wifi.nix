# The palette's Wi-Fi join rows and NetworkManager's secret prompts
# (shell/palette/wifi.js, which Palette.qml lists and calls) under
# qmltestrunner, offscreen: no window opens, no Quickshell runs, and no
# network is joined. The networks and requests are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-wifi-test"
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
    cp ${shell}/share/strata/shell/palette/wifi.js t/palette/
    cp ${./palette-wifi.qml} t/tests/tst_palette_wifi.qml
    qmltestrunner -input t/tests
    touch $out
  ''
