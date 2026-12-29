# The Access card (shell/portal/AccessCard.qml, #291) under qmltestrunner,
# offscreen: no window opens, no Quickshell runs, and no app is answered.
# The card's PanelWindow becomes a plain Item and Quickshell's types are
# stand-ins (DesktopEntries knows one app; icons never resolve).
# StrataState keeps each call for the test to read. It checks the keys:
# Enter allows only once armed, Esc denies, Tab
# reaches Deny, and Space and the arrows change choices. For app shortcuts
# (#293): rows tick and untick, a taken key cannot be ticked, Enter takes a
# new key (checked with strata-core) and the ticked ones are sent. For an
# app in the background (#297): the keys start on "This time", Esc is "This
# time" even on "Stop it", and Enter presses the focused button. For
# Hyprland's dialogs (#456): a frozen window starts on Wait and Esc waits,
# another dialog starts with no button focused and Esc closes it. The cards
# are saved as $out/card.png, $out/shortcuts.png, $out/background.png,
# $out/frozen.png, $out/hyprland.png and $out/permissions.png. For
# Permissions1: Esc is Not now, Space ticks, Enter allows the ticked rows
# once armed, and none ticked allows nothing. A denial that does not bind
# the app is said not to be enforced (#588).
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
    cp ${shell}/share/strata/shell/portal/access.js ${shell}/share/strata/shell/portal/dialogs.js ${shell}/share/strata/shell/portal/shortcuts.js ${shell}/share/strata/shell/portal/background.js ${shell}/share/strata/shell/portal/hyprdialog.js ${shell}/share/strata/shell/portal/permissions.js ${shell}/share/strata/shell/portal/FocusRing.qml t/portal/
    # The card takes turns with the polkit card (#359).
    mkdir -p t/polkit
    cp ${shell}/share/strata/shell/polkit/polkit.js t/polkit/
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
        property var parts: ({})
        signal resynced
        signal event(string method, var params)
        property var calls: []
        property var replies: ({})
        function call(method, params, callback) {
            calls = calls.concat([{ method: method, params: params }]);
            if (callback && method in replies)
                callback(null, replies[method]);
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
