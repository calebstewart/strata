# The palette's agent picker for a screenshot's Send to… (shell/palette/
# send.js, which Palette.qml draws) under qmltestrunner, offscreen: no
# window opens, and no Quickshell runs. It checks which agents and projects
# are listed, in what order, what is preselected and that the keys pass
# over group headers, for synthetic agents (never a real one).
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-send-picker-test"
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
    cp ${./send-picker.qml} t/tests/tst_send_picker.qml
    qmltestrunner -input t/tests
    touch $out
  ''
