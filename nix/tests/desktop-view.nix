# The desktop widgets (#403; shell/desktop/DesktopWidgets.qml and its
# cards) under qmltestrunner, offscreen, without DesktopWindow (whose
# PanelWindow needs Quickshell): which cards load for synthetic parts,
# where the two columns put them, what drops out, the issues card's
# GitHub reads and Home's counts (#407), and the system card's
# watch (also when it is answered after its card went), that cards
# stay across part updates, the weather card's states, and what
# DesktopShown tells strata-core (#406). Theme.qml is a Quickshell Singleton, so the test gets the same
# file as a plain QtObject; StrataState and AgentWindows are stand-ins.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-desktop-view-test"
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
    s=${shell}/share/strata/shell
    mkdir -p t/desktop t/overlay t/agents t/sysmon t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      $s/Theme.qml > t/Theme.qml
    cp $s/GlassPanel.qml t/
    cp $s/desktop/{desktop,weather}.js t/desktop/
    for f in $s/desktop/*.qml; do
      [ "$(basename "$f")" = DesktopWindow.qml ] || cp "$f" t/desktop/
    done
    cp $s/overlay/{Box,Agenda,AgentsSection,MediaCard,Glyph}.qml $s/overlay/{agenda,MediaSelection}.js t/overlay/
    cp $s/sysmon/{Spark.qml,sysmon.js} t/sysmon/
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property bool connected: true
        property var parts: ({})
        readonly property var projects: parts.projects ?? []
        readonly property var hyprland: parts.hyprland ?? null
        signal resynced
        signal event(string method, var params)
        property var calls: []
        property var replies: ({})
        // Methods that fail: their errors ({code, message, data}).
        property var errors: ({})
        // Methods whose answer waits for the test: their callbacks.
        property var holding: []
        property var held: []
        function call(method, params, callback) {
            calls = calls.concat([{ method: method, params: params }]);
            if (callback && holding.includes(method))
                held = held.concat([callback]);
            else if (callback && errors[method])
                callback(errors[method], null);
            else if (callback)
                callback(null, replies[method] ?? null);
        }
    }
    QML
    cat > t/agents/AgentWindows.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property var opened: []
        function open(project, agent) { opened = opened.concat([[project, agent]]); }
    }
    QML
    cp $s/agents/KeyedModel.qml t/agents/
    {
      echo 'singleton AgentWindows 1.0 AgentWindows.qml'
      echo 'KeyedModel 1.0 KeyedModel.qml'
    } > t/agents/qmldir
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
    } > t/qmldir
    cp ${./desktop-view.qml} t/tests/tst_desktop_view.qml
    qmltestrunner -input t/tests
    touch $out
  ''
