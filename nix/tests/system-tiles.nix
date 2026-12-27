# The overlay's system tiles (shell/overlay/SystemTiles.qml and its tiles)
# under qmltestrunner, offscreen: no window opens, no Quickshell runs, and no
# real network, Bluetooth, audio or backlight is read. A plain object stands
# in for SystemInfo, and the test walks it through every state the tiles
# show. BluetoothRequests, which only reads plain values, is tested directly,
# and so is MediaSelection; a plain list of players stands in for MediaInfo.
#
# The tiles use QtQuick alone (and QtQuick.Effects, for the card's art),
# besides the Theme; the generated Theme is a Quickshell Singleton, so the
# test gets the same file as a plain QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-system-tiles-test"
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
    mkdir -p t/overlay t/tests
    # reducedMotion is writable here, so a test can turn it on.
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      -e 's/readonly property bool reducedMotion:/property bool reducedMotion:/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    echo 'singleton Theme 1.0 Theme.qml' > t/qmldir
    cp ${shell}/share/strata/shell/overlay/{BacklightWriter,SystemTiles,Tile,SliderTile,TileIcon,TileRequest,Glyph,ChevronButton,ListPanel,BluetoothRequests,MediaCard}.qml ${shell}/share/strata/shell/overlay/{MediaSelection,backlight}.js t/overlay/
    cp ${shell}/share/strata/shell/{capture,display,nightlight,timers}.js t/
    cp ${./system-tiles.qml} t/tests/tst_system_tiles.qml
    qmltestrunner -input t/tests
    touch $out
  ''
