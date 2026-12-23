# The palette's conversation search (#253, shell/palette/conversations.js,
# which Palette.qml shows) under qmltestrunner, offscreen: no window opens,
# no Quickshell runs, and no strata-core is asked.
# The hits are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-conversations-test"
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
    cp ${shell}/share/strata/shell/palette/conversations.js t/palette/
    cp ${./palette-conversations.qml} t/tests/tst_palette_conversations.qml
    qmltestrunner -input t/tests
    touch $out
  ''
