# The desktop widgets' rules (#403; shell/desktop/desktop.js) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks when a workspace counts as empty, which monitor a special
# workspace covers, which widgets show, how they
# split into the two columns and drop out when they do not fit, the
# clock's tick, the Projects rows, and the weather card's rules (#406).
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-desktop-test"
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
    mkdir -p t/desktop t/tests
    cp ${shell}/share/strata/shell/desktop/{desktop,weather}.js t/desktop/
    cp ${./desktop.qml} t/tests/tst_desktop.qml
    qmltestrunner -input t/tests
    touch $out
  ''
