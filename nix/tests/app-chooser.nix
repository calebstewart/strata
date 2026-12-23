# The palette's Open with… (shell/palette/chooser.js, which Palette.qml
# draws for an `appChooser` portal dialog, #294) under qmltestrunner,
# offscreen: no window opens, and no Quickshell runs. It checks which apps
# are listed, in what order, what is preselected and what is answered, for
# synthetic dialogs (never a real portal call).
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-app-chooser-test"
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
    cp ${shell}/share/strata/shell/palette/chooser.js t/palette/
    cp ${./app-chooser.qml} t/tests/tst_app_chooser.qml
    qmltestrunner -input t/tests
    touch $out
  ''
