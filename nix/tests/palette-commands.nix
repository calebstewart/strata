# Palette commands apps add over D-Bus and their app views (#524, #527:
# shell/palette/commands.js, which Palette.qml ranks with the rest) under
# qmltestrunner, offscreen: no window opens, no Quickshell runs, and no
# strata-core is asked. The `commands` part is synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-commands-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    mkdir -p t/palette t/tests
    cp ${shell}/share/strata/shell/palette/commands.js t/palette/
    cp ${./palette-commands.qml} t/tests/tst_palette_commands.qml
    qmltestrunner -input t/tests
    touch $out
  ''
