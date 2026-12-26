# The Bluetooth pairing card (shell/bluetooth/PairCard.qml, #438) under
# qmltestrunner, offscreen: no window opens, no Quickshell runs, and nothing
# reaches BlueZ. The card's PanelWindow becomes a plain Item and
# Quickshell's types are stand-ins (icons never resolve). StrataState keeps
# each call for the test to read, and the `bluetooth` part is synthetic. It
# checks that a request is said to be shown once, and not while the screen
# is locked; Enter confirms only once armed and never on a code to type on
# the device; a PIN is sent once valid and the field empties; Esc and
# Cancel call the pairing off; the card waits behind a polkit or portal
# card; and the digits typed on a keyboard so far are marked. pairing.js
# is checked on its own too. The cards are saved as $out/confirm.png,
# $out/keyboard.png and $out/pin.png.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-pair-card-test"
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
    mkdir -p t/agents t/portal t/polkit t/bluetooth t/tests $out
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cp ${shell}/share/strata/shell/GlassPanel.qml t/
    cp ${shell}/share/strata/shell/agents/ChatButton.qml t/agents/
    cp ${shell}/share/strata/shell/portal/access.js ${shell}/share/strata/shell/portal/FocusRing.qml t/portal/
    cp ${shell}/share/strata/shell/polkit/polkit.js t/polkit/
    cp ${shell}/share/strata/shell/bluetooth/pairing.js t/bluetooth/
    # The window's own lines go; the rest of the card is as shipped.
    sed -e '/^import Quickshell/d' \
      -e 's/^PanelWindow {/Item {/' \
      -e '/^    screen: /d' -e '/^    exclusionMode: /d' -e '/^    color: "transparent"$/d' \
      -e '/^    WlrLayershell\./d' \
      ${shell}/share/strata/shell/bluetooth/PairCard.qml > t/bluetooth/PairCard.qml
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property bool connected: true
        property var parts: ({})
        signal resynced
        signal event(string method, var params)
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
    } > t/qmldir
    cp ${./pair-card.qml} t/tests/tst_pair_card.qml
    qmltestrunner -input t/tests
  ''
