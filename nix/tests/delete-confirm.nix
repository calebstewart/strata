# The agent window's "Delete…" confirm (shell/agents/DeleteConfirm.qml,
# #178) under qmltestrunner, offscreen: no window opens, no Quickshell runs,
# and nothing is deleted. StrataState is a stand-in that keeps each call's
# callback for the test to answer. The session reaches the confirm as it
# does in the agent window: a tab's modelData, through the tab menu.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-delete-confirm-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.inter ]; };
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    mkdir -p t/agents t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        // Every call not answered yet: { method, params, callback }.
        property var calls: []
        function call(method, params, callback) {
            calls = calls.concat([{ method: method, params: params, callback: callback }]);
        }
    }
    QML
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
    } > t/qmldir
    cp ${shell}/share/strata/shell/agents/{DeleteConfirm,SessionMenu}.qml t/agents/
    cp ${./delete-confirm.qml} t/tests/tst_delete_confirm.qml
    qmltestrunner -input t/tests
    touch $out
  ''
