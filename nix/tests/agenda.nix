# The agenda under the overlay's clock (#261; shell/overlay/agenda.js, which
# Agenda.qml shows) under qmltestrunner, offscreen: no window opens, and no
# Quickshell runs. It checks which rows a `calendar` part makes in the room
# there is: past events dropped, the ongoing one marked, "+N more", and the
# status line, for synthetic parts; and what a click on a row does
# (#376: Agenda.qml's Join chip and detail card, agenda-view.qml). Theme.qml
# is a Quickshell Singleton, so the test gets the same file as a plain
# QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-agenda-test"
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
    s=${shell}/share/strata/shell
    mkdir -p t/overlay t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      $s/Theme.qml > t/Theme.qml
    echo 'singleton Theme 1.0 Theme.qml' > t/qmldir
    cp $s/overlay/{agenda.js,Agenda.qml} t/overlay/
    cp ${./agenda.qml} t/tests/tst_agenda.qml
    cp ${./agenda-view.qml} t/tests/tst_agenda_view.qml
    qmltestrunner -input t/tests
    touch $out
  ''
