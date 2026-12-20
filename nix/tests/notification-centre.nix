# The notification centre's list (shell/notifications/centre.js, which
# Drawer.qml draws) under qmltestrunner, offscreen: no window opens, and no
# Quickshell runs. It checks the grouping, ordering and folding for
# synthetic notifications (never a real one), and the Chip toggle, which
# takes the generated Theme as a plain QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-notification-centre-test"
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
    mkdir -p t/notifications t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    echo 'singleton Theme 1.0 Theme.qml' > t/qmldir
    cp ${shell}/share/strata/shell/notifications/Chip.qml t/notifications/
    cp ${shell}/share/strata/shell/notifications/centre.js t/notifications/
    cp ${./notification-centre.qml} t/tests/tst_notification_centre.qml
    cp ${./chip.qml} t/tests/tst_chip.qml
    qmltestrunner -input t/tests
    touch $out
  ''
