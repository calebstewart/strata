# The agent host's chip and its popover (shell/agents/HostChip.qml,
# HostPopover.qml) under qmltestrunner, offscreen. StrataState is a
# stand-in whose `agentHost` part each test sets.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-host-chip-test"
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
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property var parts: ({})
    }
    QML
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
    } > t/qmldir
    cp ${shell}/share/strata/shell/agents/{HostChip,HostPopover,Spinner,CopyButton}.qml t/agents/
    cp ${./host-chip.qml} t/tests/tst_host_chip.qml
    qmltestrunner -input t/tests
    touch $out
  ''
