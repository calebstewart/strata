# The design and review notes a sent prompt carried
# (shell/agents/PromptNotes.qml, PromptReviewNotes.qml) under
# qmltestrunner, offscreen: no window opens, and no Quickshell runs. It
# checks that each note is a card with what it is pinned to and the note,
# as plain text, and that markup from the page or the diff stays text. The
# notes are synthetic.
#
# The view uses QtQuick alone, besides the Theme; the generated Theme is a
# Quickshell Singleton, so the test gets the same file as a plain QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-prompt-notes-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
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
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Modifiers.qml > t/Modifiers.qml
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton Modifiers 1.0 Modifiers.qml'
    } > t/qmldir
    cp ${shell}/share/strata/shell/agents/{PromptNotes,PromptReviewNotes,SelectableText}.qml t/agents/
    cp ${shell}/share/strata/shell/agents/{syntax,links}.js t/agents/
    cp ${./prompt-notes.qml} t/tests/tst_prompt_notes.qml
    qmltestrunner -input t/tests
    touch $out
  ''
