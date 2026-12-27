# Remote access's setup dialog (shell/agents/RemoteSetup.qml, #260) under
# qmltestrunner, offscreen: no window opens, no Quickshell runs, and no
# token goes anywhere. The dialog's PanelWindow becomes a plain Item;
# StrataState keeps each call, with its callback, for the test to answer,
# and the agentRemote part is synthetic. It checks that others the bridge
# found in the server are listed, with who is a person and who reads every
# channel, and that "Go on with them in the server" confirms exactly them,
# for that server (agent.remote.confirm). The dialog is saved as
# $out/others.png.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-remote-setup-test"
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
    mkdir -p t/agents t/tests $out
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    # The window's own lines go; the rest of the dialog is as shipped.
    sed -e '/^import Quickshell/d' \
      -e 's/^PanelWindow {/Item {/' \
      -e '/^    screen: /d' -e '/^    exclusionMode: /d' -e '/^    color: "transparent"$/d' \
      -e '/^    WlrLayershell\./d' \
      -e '/^    anchors {$/,/^    }$/d' \
      ${shell}/share/strata/shell/agents/RemoteSetup.qml > t/agents/RemoteSetup.qml
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property var parts: ({})
        // Every call not answered yet: { method, params, callback }.
        property var calls: []
        function call(method, params, callback) {
            calls = calls.concat([{ method: method, params: params, callback: callback }]);
        }
    }
    QML
    cat > t/RemoteAccess.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        signal setupRequested(string agentId)
    }
    QML
    cat > t/Out.qml <<QML
    pragma Singleton
    import QtQuick

    QtObject {
        readonly property string dir: "$out"
    }
    QML
    {
      echo 'singleton Out 1.0 Out.qml'
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
      echo 'singleton RemoteAccess 1.0 RemoteAccess.qml'
    } > t/qmldir
    cp ${./remote-setup.qml} t/tests/tst_remote_setup.qml
    qmltestrunner -input t/tests
  ''
