# The overlay's tab strip (shell/overlay/TabStrip.qml) under qmltestrunner,
# offscreen: no window opens, and no Quickshell runs. It checks which project
# the strip reports under the pointer (`hotProject`), which the status line
# reads to brighten its own segment while the peek covers it, and the counts
# under each name, today's focused time included.
#
# The strip's singletons are stubbed with plain QML (synthetic projects, no
# battery); the Theme is the generated one as a plain QtObject, and
# StatusLayout is the real file.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-tab-strip-test"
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
    mkdir -p t/overlay t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cp ${shell}/share/strata/shell/StatusLayout.qml ${shell}/share/strata/shell/capture.js ${shell}/share/strata/shell/power.js t/
    cp ${shell}/share/strata/shell/PeekBody.qml ${shell}/share/strata/shell/GlassPanel.qml t/
    cp ${shell}/share/strata/shell/overlay/TabStrip.qml t/overlay/
    cat > t/StatusSegments.qml <<'EOF'
    pragma Singleton
    import QtQuick

    QtObject {
        property var projects: []
        readonly property bool unread: false
        readonly property bool needsYou: false
        readonly property var waitingAgents: []
        readonly property var needsParts: ({ lead: "", tail: "" })
        readonly property int unreadCount: 0
        property var captureUses: []
        readonly property bool capturing: captureUses.length > 0
        property bool captureQuiet: false
        function projectColor(p) {
            return Theme.projectColor(p.color);
        }
    }
    EOF
    cat > t/Battery.qml <<'EOF'
    pragma Singleton
    import QtQuick

    QtObject {
        property bool present: false
        readonly property real percent: 0
        readonly property var device: ({})
        readonly property bool full: false
        readonly property bool charging: false
        property bool chargingNow: false
        property bool pluggedIn: false
        readonly property real charge: 0
        readonly property bool critical: false
        readonly property bool low: false
        function color(c) {
            return c;
        }
    }
    EOF
    cat > t/StrataState.qml <<'EOF'
    pragma Singleton
    import QtQuick

    QtObject {
        property var handler: null
        property bool connected: false
        property var parts: ({})
        function call(name, args) {
            if (handler)
                handler(name, args);
        }
    }
    EOF
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton StatusSegments 1.0 StatusSegments.qml'
      echo 'singleton Battery 1.0 Battery.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
      echo 'StatusLayout 1.0 StatusLayout.qml'
      echo 'PeekBody 1.0 PeekBody.qml'
      echo 'GlassPanel 1.0 GlassPanel.qml'
    } > t/qmldir
    cp ${./tab-strip.qml} t/tests/tst_tab_strip.qml
    cp ${./peek-body.qml} t/tests/tst_peek_body.qml
    qmltestrunner -input t/tests
    touch $out
  ''
