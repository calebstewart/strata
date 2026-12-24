# What a project opens with, in the palette (shell/palette/firstopen.js,
# which Palette.qml draws for "<project> opens with…", #365) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks the rows, their order, ticking, the preselected row and what is
# saved, for synthetic projects and apps.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-first-open-test"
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
    cp ${shell}/share/strata/shell/palette/firstopen.js t/palette/
    cp ${./first-open.qml} t/tests/tst_first_open.qml
    qmltestrunner -input t/tests
    touch $out
  ''
