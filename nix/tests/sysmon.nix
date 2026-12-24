# The system monitor's logic (#397; shell/sysmon/sysmon.js, which
# SystemMonitor.qml shows) under qmltestrunner, offscreen: the history the
# charts draw, sorting and filtering the process list, the numbers' text,
# and what the kill bar asks and answers, for synthetic samples.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-sysmon-test"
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
    mkdir -p t/sysmon t/tests
    cp ${shell}/share/strata/shell/sysmon/sysmon.js t/sysmon/
    cp ${./sysmon.qml} t/tests/tst_sysmon.qml
    qmltestrunner -input t/tests
    touch $out
  ''
