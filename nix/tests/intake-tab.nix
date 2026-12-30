# The agent window's project tab (#149) under qmltestrunner, offscreen: no
# window opens, no Quickshell runs, and no session starts. It checks the
# pieces with synthetic data: the project tab (a tab without a close), the
# blank tab's sessions in flight and parked ideas, the proposal card (edits
# kept, Start and Start in the background sending them, keys dropped on a
# narrow card, plain text), the GitHub write card (edits sent with Approve,
# an edit's diff, a duplicate's close, the receipt), the message card
# (#375: the recipient and text sent as edited, the receipt), what both say
# of characters that cannot be seen and of text that scrolls (#641), the project's default
# mode on the
# blank tab and the card (#175), the open issues (rows, hover Start and
# Open, taken, labels, stale lists and errors) and an issue's card, a brief
# from intake folding, Esc closing either card, and the tab's menu.
#
# The pieces use QtQuick alone, besides the Theme; the generated Theme is a
# Quickshell Singleton, so the test gets the same file as a plain QtObject.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-intake-tab-test"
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
    sed -e 's/^import Quickshell$//' -e 's/^Singleton {/QtObject {/' \
      ${shell}/share/strata/shell/Modifiers.qml > t/Modifiers.qml
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton Modifiers 1.0 Modifiers.qml'
    } > t/qmldir
    cp ${shell}/share/strata/shell/agents/{Tab,Spinner,KeyedModel,IntakeSnapshot,IssueList,ChatButton,ProposalCard,GithubWriteCard,MessageCard,BriefBubble,Markdown,CopyButton,SelectableText,SessionMenu}.qml \
      ${shell}/share/strata/shell/agents/{syntax,links,cardtext}.js t/agents/
    cp ${./intake-tab.qml} t/tests/tst_intake_tab.qml
    qmltestrunner -input t/tests
    touch $out
  ''
