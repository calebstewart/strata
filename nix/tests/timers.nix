# Timers and alarms (#436): what the palette reads from `timer 10m tea` and
# `alarm 7:30` (shell/timers.js), the rows it offers, and the overlay
# tile's countdown, under qmltestrunner, offscreen: no window opens, no
# Quickshell or strata-core runs. The timers are synthetic.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-timers-test"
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
    mkdir -p t/tests
    cp ${shell}/share/strata/shell/timers.js t/
    cp ${./timers.qml} t/tests/tst_timers.qml
    qmltestrunner -input t/tests
    touch $out
  ''
