# The palette's file chooser (shell/palette/files.js, which Palette.qml
# draws for a `fileChooser` portal dialog, #299) under qmltestrunner,
# offscreen: no window opens, and no Quickshell runs. It checks how a
# typed path is read, where a dialog starts, the places, the rows for
# opening and saving, the strip and what is answered, for synthetic
# dialogs and listings (never a real portal call or disk).
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-file-chooser-test"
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
    cp ${shell}/share/strata/shell/palette/files.js t/palette/
    cp ${./file-chooser.qml} t/tests/tst_file_chooser.qml
    qmltestrunner -input t/tests
    touch $out
  ''
