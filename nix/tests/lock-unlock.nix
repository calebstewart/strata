# The lock screen's unlock wait (shell/lock/UnlockSequence.qml) under
# qmltestrunner, offscreen: when the session unlocks after an authenticated
# attempt, that a second attempt cannot unlock twice, that a lock request
# during the fade-out calls the unlock off, and that safe mode does not wait.
# No window opens and no Quickshell runs; the sequence needs neither.
{
  pkgs,
  lock,
}:
pkgs.runCommand "strata-lock-unlock-test"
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
    mkdir -p t/lock t/tests
    cp ${lock}/share/strata/lock/UnlockSequence.qml t/lock/
    cp ${./lock-unlock.qml} t/tests/tst_lock_unlock.qml
    qmltestrunner -input t/tests
    touch $out
  ''
