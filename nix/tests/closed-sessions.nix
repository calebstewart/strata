# The + new tab's closed sessions (shell/agents/ClosedSessions.qml, #234)
# under qmltestrunner, offscreen: no window opens, no Quickshell runs, and
# nothing is reopened or discarded. The rows are agent.closed.list's, made
# up.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-closed-sessions-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    FONTCONFIG_FILE = pkgs.makeFontsConf {
      fontDirectories = [
        pkgs.inter
        pkgs.jetbrains-mono
      ];
    };
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    mkdir -p t/agents t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    echo 'singleton Theme 1.0 Theme.qml' > t/qmldir
    cp ${shell}/share/strata/shell/agents/{ClosedSessions,ChatButton}.qml t/agents/
    cp ${./closed-sessions.qml} t/tests/tst_closed_sessions.qml
    qmltestrunner -input t/tests
    touch $out
  ''
