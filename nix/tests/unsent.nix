# Replies a session ended without taking, on their way back to the reply box
# (#638; shell/agents/unsent.js, which AgentWindow.qml uses) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks that they join what is typed there, that one being edited comes
# back as typed, and what the status line says. The replies are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-unsent-test"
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
    mkdir -p t/agents t/tests
    cp ${shell}/share/strata/shell/agents/unsent.js t/agents/
    cp ${./unsent.qml} t/tests/tst_unsent.qml
    qmltestrunner -input t/tests
    touch $out
  ''
