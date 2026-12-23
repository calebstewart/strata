# The Access card (shell/portal/AccessCard.qml, #291) under qmltestrunner,
# offscreen: no window opens, no Quickshell runs, and no app is answered.
# The card's PanelWindow becomes a plain Item and Quickshell's types are
# stand-ins (DesktopEntries knows one app; icons never resolve).
# StrataState keeps each call for the test to read. It checks the keys:
# Enter allows only once armed, Esc denies, Tab
# reaches Deny, and Space and the arrows change choices. The card is saved
# as $out/card.png.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-access-card-test"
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
    mkdir -p t/agents t/portal t/tests $out
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cp ${shell}/share/strata/shell/GlassPanel.qml t/
    cp ${shell}/share/strata/shell/agents/ChatButton.qml t/agents/
    cp ${shell}/share/strata/shell/portal/access.js t/portal/
    # The window's own lines go; the rest of the card is as shipped.
    sed -e '/^import Quickshell/d' \
      -e 's/^PanelWindow {/Item {/' \
      -e '/^    screen: /d' -e '/^    exclusionMode: /d' -e '/^    color: "transparent"$/d' \
      -e '/^    WlrLayershell\./d' \
      -e 's/ClippingRectangle {/Rectangle {/' \
      ${shell}/share/strata/shell/portal/AccessCard.qml > t/portal/AccessCard.qml
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property bool connected: true
        signal resynced
        property var calls: []
        function call(method, params, callback) {
            calls = calls.concat([{ method: method, params: params }]);
        }
    }
    QML
    cat > t/Quickshell.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        function iconPath(name, check) { return ""; }
    }
    QML
    cat > t/DesktopEntries.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        function byId(id) { return id === "org.chromium.Chromium" ? { name: "Chromium", icon: "" } : null; }
        function heuristicLookup(name) { return null; }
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
      echo 'singleton Quickshell 1.0 Quickshell.qml'
      echo 'singleton DesktopEntries 1.0 DesktopEntries.qml'
    } > t/qmldir
    cp ${./access-card.qml} t/tests/tst_access_card.qml
    qmltestrunner -input t/tests
  ''
