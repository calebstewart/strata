# Removable drives (#435) in the palette and the shade (shell/palette/
# drives.js, which Palette.qml ranks and DrivesSection.qml draws) under
# qmltestrunner, offscreen: no window opens, no Quickshell runs, and no
# strata-core is asked. The `drives` part is synthetic. wifi.js comes too,
# for the passphrase prompt's keys.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-drives-test"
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
    cp ${shell}/share/strata/shell/palette/drives.js t/palette/
    cp ${shell}/share/strata/shell/palette/wifi.js t/palette/
    cp ${./palette-drives.qml} t/tests/tst_palette_drives.qml
    qmltestrunner -input t/tests
    touch $out
  ''
