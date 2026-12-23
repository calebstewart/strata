# The lock screen's volume and brightness pill (shell/lock/LockPill.qml, #276)
# under qmltestrunner, offscreen: that it shows only on the screen LockOsd
# picked, with LockOsd's level, and that the lock package carries the shared
# pill in the layout its imports need. LockOsd.qml itself needs Quickshell
# (PipeWire, Hyprland, IPC), so a plain QtObject stands in for it.
#
# The generated Theme is a Quickshell Singleton, so the test gets the same
# file as a plain QtObject, as in osd.nix.
{
  pkgs,
  lock,
}:
pkgs.runCommand "strata-lock-osd-test"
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
    l=${lock}/share/strata/lock
    for f in LockOsd.qml LockPill.qml GlassPanel.qml osd/OsdPill.qml osd/OsdState.qml overlay/Glyph.qml; do
      test -f "$l/$f" || { echo "the lock package lacks $f"; exit 1; }
    done
    mkdir -p t/osd t/overlay t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      "$l/Theme.qml" > t/Theme.qml
    cp "$l/GlassPanel.qml" "$l/LockPill.qml" t/
    printf 'singleton Theme 1.0 Theme.qml\nGlassPanel 1.0 GlassPanel.qml\nLockPill 1.0 LockPill.qml\n' > t/qmldir
    cp "$l"/osd/{OsdState,OsdPill}.qml t/osd/
    cp "$l/overlay/Glyph.qml" t/overlay/
    cp ${./lock-osd.qml} t/tests/tst_lock_osd.qml
    qmltestrunner -input t/tests
    touch $out
  ''
