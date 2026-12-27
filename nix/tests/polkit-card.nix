# The polkit card (shell/polkit/PolkitCard.qml, #359) under qmltestrunner,
# offscreen: no window opens, no Quickshell runs, and nothing reaches
# polkit. The card's PanelWindow becomes a plain Item and Quickshell's types
# are stand-ins (icons never resolve). StrataState keeps each call for the
# test to read, and the `polkit` part is synthetic. It checks that each
# request is said to be shown once (also while it waits); Enter sends only
# once armed, never an empty field, and empties the field at once; Esc
# cancels, also with no prompt; the lock hides the card and drops what was
# typed; the card and the portal card take turns; a failure empties the
# field and shows the error; the identities change with ← →; and pkexec's
# command line stays off while the screen is shared, also when the message
# named it. polkit.js is checked on its own too. The cards are saved as
# $out/polkit.png, $out/identities.png, $out/failed.png and
# $out/fingerprint.png.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-polkit-card-test"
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
    mkdir -p t/agents t/portal t/polkit t/tests $out
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cp ${shell}/share/strata/shell/GlassPanel.qml t/
    cp ${shell}/share/strata/shell/agents/ChatButton.qml t/agents/
    cp ${shell}/share/strata/shell/portal/access.js ${shell}/share/strata/shell/portal/FocusRing.qml t/portal/
    cp ${shell}/share/strata/shell/polkit/polkit.js t/polkit/
    # The window's own lines go; the rest of the card is as shipped.
    sed -e '/^import Quickshell/d' \
      -e 's/^PanelWindow {/Item {/' \
      -e '/^    screen: /d' -e '/^    exclusionMode: /d' -e '/^    color: "transparent"$/d' \
      -e '/^    WlrLayershell\./d' \
      ${shell}/share/strata/shell/polkit/PolkitCard.qml > t/polkit/PolkitCard.qml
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
    cp ${./polkit-card.qml} t/tests/tst_polkit_card.qml
    qmltestrunner -input t/tests
  ''
