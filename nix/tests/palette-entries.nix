# The palette's agent sessions, system toggles, project actions and desktop
# apps with their actions
# (shell/palette/entries.js, which Palette.qml ranks with the rest) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks which agents get a "Go to" entry and where it goes, that each
# toggle says what it will do, which projects can be renamed, closed or
# forgotten, and what a project's row says, for synthetic agents, devices
# and projects (never a real one).
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-palette-entries-test"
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
    cp ${shell}/share/strata/shell/palette/entries.js t/palette/
    cp ${./palette-entries.qml} t/tests/tst_palette_entries.qml
    qmltestrunner -input t/tests
    touch $out
  ''
