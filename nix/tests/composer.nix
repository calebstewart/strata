# The agent window's reply box (shell/agents/Composer.qml) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks that the highlighted copy of the text lines up with the editor
# character for character, the slash-command popup's keys, @file
# mentions, the attachment chips and Ctrl+V, and the approve bar.
#
# Composer uses QtQuick alone, besides the Theme; the generated Theme is a
# Quickshell Singleton, so the test gets the same file as a plain QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-composer-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    # The UI's own fonts, so text is measured as it is shown.
    FONTCONFIG_FILE = pkgs.makeFontsConf {
      fontDirectories = [
        pkgs.inter
        pkgs.jetbrains-mono
      ];
    };
  }
  ''
    export HOME=$TMPDIR
    export QML_IMPORT_PATH=${pkgs.qt6.qtdeclarative}/lib/qt-6/qml
    export QT_PLUGIN_PATH=${pkgs.qt6.qtbase}/lib/qt-6/plugins
    mkdir -p t/agents t/tests
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Theme.qml > t/Theme.qml
    echo 'singleton Theme 1.0 Theme.qml' > t/qmldir
    cp ${shell}/share/strata/shell/agents/{Composer,NotesBar,ApproveBar,QueuedPrompts,AttachmentChips}.qml ${shell}/share/strata/shell/agents/approve.js t/agents/
    cp ${./composer.qml} t/tests/tst_composer.qml
    qmltestrunner -input t/tests
    touch $out
  ''
