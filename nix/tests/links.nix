# Web addresses in the conversation's text (shell/agents/links.js, through
# SelectableText.qml) under qmltestrunner, offscreen: no window opens, and no
# Quickshell runs. It checks which addresses are found and where they end,
# that marking them only adds tags, that holding Ctrl swaps in the marked
# text without changing its characters, the selection or what is copied,
# and that the address under a point is found, on any line it wraps over.
# The text is synthetic.
#
# The view uses QtQuick alone, besides the Theme and Modifiers; those are
# Quickshell Singletons, so the test gets the same files as plain QtObjects.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-links-test"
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
    cp ${shell}/share/strata/shell/agents/{Markdown,SelectableText,CopyButton}.qml t/agents/
    cp ${shell}/share/strata/shell/agents/{syntax,links}.js t/agents/
    cp ${./links.qml} t/tests/tst_links.qml
    qmltestrunner -input t/tests
    touch $out
  ''
