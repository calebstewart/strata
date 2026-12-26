# The slot badge (shell/layout, #442) under qmltestrunner, offscreen: the
# count of side windows waiting off-screen, Hyprland's answers, the pointer
# over the badge (slot.js), and the pill's fade (SlotPill). No window opens
# and no Hyprland runs; SlotBadge.qml, which asks it, only feeds these.
#
# The generated Theme is a Quickshell Singleton, so the test gets the same
# file as a plain QtObject, as in osd.nix.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-slot-badge-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    FONTCONFIG_FILE = pkgs.makeFontsConf {
      fontDirectories = [ pkgs.inter ];
    };
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    mkdir -p t/layout t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cp ${shell}/share/strata/shell/GlassPanel.qml t/
    printf 'singleton Theme 1.0 Theme.qml\nGlassPanel 1.0 GlassPanel.qml\n' > t/qmldir
    cp ${shell}/share/strata/shell/layout/{SlotPill.qml,slot.js} t/layout/
    cp ${./slot-badge.qml} t/tests/tst_slot_badge.qml
    ulimit -v 4000000
    qmltestrunner -input t/tests
    touch $out
  ''
