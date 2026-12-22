# The palette's screen-share picker (shell/palette/share.js, which
# Palette.qml draws) under qmltestrunner, offscreen: no window opens, and no
# Quickshell runs. It checks what is listed, grouped how, and what is
# preselected, for a synthetic share.pick event (never a real desktop).
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-share-picker-test"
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
    cp ${shell}/share/strata/shell/palette/send.js t/palette/
    cp ${shell}/share/strata/shell/palette/share.js t/palette/
    cp ${./share-picker.qml} t/tests/tst_share_picker.qml
    qmltestrunner -input t/tests
    touch $out
  ''
