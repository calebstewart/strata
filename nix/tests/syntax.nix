# Code coloured by syntax (shell/agents/syntax.js, through SelectableText.qml
# and Markdown.qml's code blocks) under qmltestrunner, offscreen: no window
# opens, and no Quickshell runs. It checks that a code block with spans is
# drawn coloured, that every character of its text is one character of what
# is drawn (so selecting and copying give the text), and that spans which do
# not fit the text fall back to plain text. The code is synthetic.
#
# The views use QtQuick alone, besides the Theme; the generated Theme is a
# Quickshell Singleton, so the test gets the same file as a plain QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-syntax-test"
  {
    nativeBuildInputs = [
      pkgs.qt6.qtbase
      pkgs.qt6.qtdeclarative
    ];
    QT_QPA_PLATFORM = "offscreen";
    LANG = "C.UTF-8";
    # The UI's own fonts, italic faces included.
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
    cp ${shell}/share/strata/shell/agents/{Markdown,SelectableText,CopyButton}.qml t/agents/
    cp ${shell}/share/strata/shell/agents/{syntax,links}.js t/agents/
    cp ${./syntax.qml} t/tests/tst_syntax.qml
    qmltestrunner -input t/tests
    touch $out
  ''
