# An agent's conversation (shell/agents/Conversation.qml) under
# qmltestrunner, offscreen: no window opens, no Quickshell runs, and no
# strata-core. It checks that the view settles at the very end of a history
# and follows new items there, that scrolling up leaves it where it is until
# it is scrolled back down, that opening a call keeps its line in place
# (and stops the follow) and folding it again follows on, that resizing
# keeps it at the end, that a resync waits for a hidden conversation to
# show, that a folded tool call builds no detail (#168), and that messages
# between sessions show: a card for one received, a send, a sub-agent's
# report, and a held message's card and its delivery; that a long code
# block (in a prompt or a reply) and a long prompt fold, keep their text
# whole, and stay open when their row is made again. The items are
# synthetic.
#
# The view uses QtQuick alone, besides the Theme and StrataState: the
# generated Theme is a Quickshell Singleton, so the test gets the same file
# as a plain QtObject, and StrataState is a stub the test sends the
# stream's notifications through.
{
  pkgs,
  shell,
}:
pkgs.runCommand "strata-conversation-test"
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
    cat > t/StrataState.qml <<'QML'
    pragma Singleton
    import QtQuick

    QtObject {
        property var calls: []
        signal event(string method, var params)
        signal resynced
        function call(method, params, callback) {
            calls.push({ method: method, params: params });
        }
    }
    QML
    {
      echo 'singleton Theme 1.0 Theme.qml'
      echo 'singleton Modifiers 1.0 Modifiers.qml'
      echo 'singleton StrataState 1.0 StrataState.qml'
    } > t/qmldir
    cp ${shell}/share/strata/shell/agents/{Conversation,Markdown,ToolDetail,CopyButton,SelectableText,BriefBubble,RequestCard,FollowUpChip,ChatButton,PromptNotes,PromptReviewNotes,AttachmentChips,ReceiptLine}.qml \
      ${shell}/share/strata/shell/agents/{syntax,links}.js t/agents/
    cp ${./conversation.qml} t/tests/tst_conversation.qml
    qmltestrunner -input t/tests
    touch $out
  ''
