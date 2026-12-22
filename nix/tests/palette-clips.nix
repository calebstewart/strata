# The palette's clipboard history rows and preview footer (shell/palette/
# clips.js, which Palette.qml ranks and shows) under qmltestrunner,
# offscreen: no window opens, no Quickshell runs, and no clipboard is read.
# The clips are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-clips-test"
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
    cp ${shell}/share/strata/shell/palette/clips.js t/palette/
    cp ${./palette-clips.qml} t/tests/tst_palette_clips.qml
    qmltestrunner -input t/tests
    touch $out
  ''
