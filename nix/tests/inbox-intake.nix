# What projects' intake conversations wait on you for, as rows of the inbox
# (#642; shell/inbox/intake.js, which Inbox.qml uses) under qmltestrunner,
# offscreen: no window opens, and no Quickshell runs. It checks that a message
# needs you without its text showing, that a GitHub change has a group of its
# own, and the order. The conversations are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-inbox-intake-test"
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
    mkdir -p t/inbox t/tests
    cp ${shell}/share/strata/shell/inbox/intake.js t/inbox/
    cp ${./inbox-intake.qml} t/tests/tst_inbox_intake.qml
    qmltestrunner -input t/tests
    touch $out
  ''
