# When the overlay is up (shell/overlay/OverlayState.qml) under
# qmltestrunner, offscreen: the hold delay, the drag grace, the pinned state
# and the safety timeout, driven the way Overlay.qml and the tiles drive them.
# No window opens and no Quickshell runs; the state needs neither.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-overlay-state-test"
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
    mkdir -p t/overlay t/tests
    cp ${shell}/share/strata/shell/overlay/OverlayState.qml t/overlay/
    cp ${./overlay-state.qml} t/tests/tst_overlay_state.qml
    qmltestrunner -input t/tests
    touch $out
  ''
