# The system monitor's cards, process row, kill bar, view tabs and About
# view (#397; shell/sysmon)
# under qmltestrunner, offscreen, from a stand-in for SystemMonitor.qml
# (whose PanelWindow needs Quickshell): what each shows for a synthetic
# sample. Theme.qml is a Quickshell Singleton, so the test gets the same
# file as a plain QtObject, as in status-strip.nix.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-sysmon-view-test"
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
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    echo 'singleton Theme 1.0 Theme.qml' > t/qmldir
    mkdir -p t/inbox
    cp ${shell}/share/strata/shell/inbox/KeyHint.qml t/inbox/
    cp ${shell}/share/strata/shell/StrataMark.qml t/
    cp ${shell}/share/strata/shell/sysmon/* t/sysmon/
    cp ${./sysmon-view.qml} t/tests/tst_sysmon_view.qml
    qmltestrunner -input t/tests
    touch $out
  ''
