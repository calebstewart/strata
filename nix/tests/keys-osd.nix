# The keys just pressed (#495, shell/osd) under qmltestrunner, offscreen:
# the keycaps and titles (keys.js), the rows kept (KeysState: repeats
# merged, held, at most three) and the pill drawn (KeyChord). No window
# opens and no Quickshell runs; KeysOsd.qml, which reads the `keys` part,
# only feeds these.
#
# The generated Theme is a Quickshell Singleton, so the test gets the same
# file as a plain QtObject, as in osd.nix.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-keys-osd-test"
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
    mkdir -p t/osd t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    cp ${shell}/share/strata/shell/GlassPanel.qml t/
    printf 'singleton Theme 1.0 Theme.qml\nGlassPanel 1.0 GlassPanel.qml\n' > t/qmldir
    cp ${shell}/share/strata/shell/osd/{KeysState,KeyChord}.qml ${shell}/share/strata/shell/osd/keys.js t/osd/
    cp ${./keys-osd.qml} t/tests/tst_keys_osd.qml
    qmltestrunner -input t/tests
    touch $out
  ''
