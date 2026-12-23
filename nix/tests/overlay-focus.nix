# Focus mode in the overlay's Notifications box (shell/overlay/FocusBadge.qml,
# #335) under qmltestrunner, offscreen: on (timed and until turned off), off,
# other projects in focus, no focused project, and strata-core down.
#
# The generated Theme is a Quickshell Singleton, so the test gets the same
# file as a plain QtObject, as in system-tiles.nix.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-overlay-focus-test"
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
    mkdir -p t/overlay t/notifications t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    echo 'singleton Theme 1.0 Theme.qml' > t/qmldir
    cp ${shell}/share/strata/shell/overlay/{FocusBadge,Glyph}.qml t/overlay/
    cp ${shell}/share/strata/shell/notifications/centre.js t/notifications/
    cp ${./overlay-focus.qml} t/tests/tst_overlay_focus.qml
    qmltestrunner -input t/tests
    touch $out
  ''
