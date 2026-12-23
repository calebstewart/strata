# The agent window's status strip (shell/agents/StatusStrip.qml) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks what the strip says for synthetic agents (never a real session):
# the state, tool and turn, the context meter, the todo and task lines and
# their collapse to a count,
# the model and mode controls, and their menu and Bypass confirm.
#
# The strip uses QtQuick alone, besides the Theme; the generated Theme is a
# Quickshell Singleton, so the test gets the same file as a plain QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-status-strip-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    # The UI's own fonts, so text is measured as it is shown.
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
    cp ${shell}/share/strata/shell/agents/{StatusStrip,Spinner,KeyedModel,ChatButton,ModelMode,PickMenu,BypassConfirm}.qml t/agents/
    cp ${./status-strip.qml} t/tests/tst_status_strip.qml
    qmltestrunner -input t/tests
    touch $out
  ''
