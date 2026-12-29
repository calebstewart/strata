# The shell's handling of portal dialogs (shell/portal/dialogs.js, which
# PortalDialogs.qml runs, access.js, the Access card's, and shortcuts.js, app
# shortcuts' card rows, key capture and Keys list) under qmltestrunner, offscreen: which dialogs are
# answered 2 and that each is answered once, what the card and the palette
# tell strata-core of the dialogs they have (taken, on screen; #463), and
# background.js, the Background card's keys and the overlay's list (#297), and
# hyprdialog.js, Hyprland's dialogs on the card (#456), for synthetic dialogs (never a real portal call).
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-portal-dialogs-test"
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
    mkdir -p t/portal t/tests
    cp ${shell}/share/strata/shell/portal/dialogs.js ${shell}/share/strata/shell/portal/access.js ${shell}/share/strata/shell/portal/shortcuts.js ${shell}/share/strata/shell/portal/background.js ${shell}/share/strata/shell/portal/hyprdialog.js ${shell}/share/strata/shell/portal/permissions.js t/portal/
    cp ${./portal-dialogs.qml} t/tests/tst_portal_dialogs.qml
    qmltestrunner -input t/tests
    touch $out
  ''
