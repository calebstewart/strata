# The volume and brightness pill (shell/osd) under qmltestrunner, offscreen:
# when it shows (OsdState) and what it draws (OsdPill). No window opens, no
# Quickshell runs, and no audio or backlight is read; Osd.qml, which reads
# them, only feeds these two plain values.
#
# The generated Theme is a Quickshell Singleton, so the test gets the same
# file as a plain QtObject, as in system-tiles.nix.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-osd-test"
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
    mkdir -p t/osd t/overlay t/notifications t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cp ${shell}/share/strata/shell/GlassPanel.qml t/
    printf 'singleton Theme 1.0 Theme.qml\nGlassPanel 1.0 GlassPanel.qml\n' > t/qmldir
    cp ${shell}/share/strata/shell/osd/{OsdState,OsdPill,PowerState,FocusState,NightLightState,PowerSaverState,DisplayState,LayoutState,UnplugState}.qml t/osd/
    cp ${shell}/share/strata/shell/{power,nightlight,display}.js t/
    cp ${shell}/share/strata/shell/notifications/centre.js t/notifications/
    cp ${shell}/share/strata/shell/overlay/Glyph.qml t/overlay/
    cp ${./osd.qml} t/tests/tst_osd.qml
    qmltestrunner -input t/tests
    touch $out
  ''
