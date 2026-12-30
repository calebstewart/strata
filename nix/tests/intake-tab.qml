// The agent window's project tab (#149): the tab itself, the blank tab's
// snapshot, its open issues, the proposal card (also an issue's), the
// GitHub write card, the message card, a brief from intake and the tab's
// menu.
// Run by nix/tests/intake-tab.nix. Everything here is synthetic.
import QtQuick
import QtTest
import "../agents"
import ".."

Rectangle {
    width: 1000
    height: 900
    color: Theme.background

    Row {
        id: bar

        spacing: Theme.spaceXs

        Tab {
            id: project

            label: "strata"
            pinned: true
            pin: Theme.projectColor(0)
            dotColor: pin
        }

        Tab {
            id: session

            label: "Toast deny test"
        }
    }

    IntakeSnapshot {
        id: snap

        y: 60
        width: 900
    }

    ProposalCard {
        id: card

        y: 400
        width: 900
    }

    // Off to the side; moved on top for the tests that use it.
    GithubWriteCard {
        id: writeCard

        x: 1000
        width: 900
    }

    SignalSpy {
        id: approves

        target: writeCard
        signalName: "approve"
    }

    SignalSpy {
        id: declines

        target: writeCard
        signalName: "decline"
    }

    SignalSpy {
        id: writeUrls

        target: writeCard
        signalName: "openUrl"
    }

    SignalSpy {
        id: sessionStarts

        target: writeCard
        signalName: "startSession"
    }

    SignalSpy {
        id: sessionEdits

        target: writeCard
        signalName: "editSession"
    }

    SignalSpy {
        id: sessionOpens

        target: writeCard
        signalName: "openSession"
    }

    // Off to the side, as the write card.
    MessageCard {
        id: messageCard

        x: 1000
        width: 900
        agents: [
            { id: "claude-code:a", state: "running" },
            { id: "claude-code:t", state: "idle" }
        ]
    }

    SignalSpy {
        id: messageSends

        target: messageCard
        signalName: "send"
    }

    SignalSpy {
        id: messageDeclines

        target: messageCard
        signalName: "decline"
    }

    SignalSpy {
        id: messageOpens

        target: messageCard
        signalName: "openSession"
    }

    function messageTarget(agent, title, branch, terminal) {
        return { agent: agent, title: title, branch: branch, name: title, terminal: terminal };
    }

    function issueRef(n, extra) {
        return Object.assign({ number: n, title: "Issue " + n, state: "open", open: true, pull: false, url: "https://github.com/o/r/issues/" + n }, extra ?? {});
    }

    BriefBubble {
        id: brief

        y: 800
        x: 20
        maxWidth: 800
    }

    // Off to the side; moved on top, inside the offscreen screen, for the
    // tests that click it.
    IssueList {
        id: issues

        x: 1000
        width: 700
    }

    // A snapshot with the issues' slot filled.
    IntakeSnapshot {
        id: slotted

        x: 1000
        width: 700
        issuesShown: true

        Rectangle {
            id: slotChild

            width: 700
            height: 120
        }
    }

    SessionMenu {
        id: menu

        width: parent.width
        height: parent.height
    }

    SignalSpy { id: projectClicks; target: project; signalName: "clicked" }
    SignalSpy { id: projectMenus; target: project; signalName: "menuRequested" }
    SignalSpy { id: projectCloses; target: project; signalName: "closeRequested" }
    SignalSpy { id: sessionCloses; target: session; signalName: "closeRequested" }
    SignalSpy { id: sessionMenus; target: session; signalName: "menuRequested" }
    SignalSpy { id: opens; target: snap; signalName: "openSession" }
    SignalSpy { id: resumes; target: snap; signalName: "resumeIdea" }
    SignalSpy { id: drops; target: snap; signalName: "dropIdea" }
    SignalSpy { id: starts; target: card; signalName: "start" }
    SignalSpy { id: backgroundStarts; target: card; signalName: "startInBackground" }
    SignalSpy { id: talks; target: card; signalName: "keepTalking" }
    SignalSpy { id: parks; target: card; signalName: "park" }
    SignalSpy { id: modeClicks; target: card; signalName: "modeClicked" }
    SignalSpy { id: snapModeClicks; target: snap; signalName: "defaultModeClicked" }
    SignalSpy { id: toggles; target: brief; signalName: "toggle" }
    SignalSpy { id: picks; target: menu; signalName: "picked" }
    SignalSpy { id: issueCards; target: issues; signalName: "openCard" }
    SignalSpy { id: issueStarts; target: issues; signalName: "quickStart" }
    SignalSpy { id: issueUrls; target: issues; signalName: "openUrl" }
    SignalSpy { id: issueSessions; target: issues; signalName: "openSession" }
    SignalSpy { id: issueLabels; target: issues; signalName: "labelPicked" }
    SignalSpy { id: issueRefreshes; target: issues; signalName: "refresh" }
    SignalSpy { id: cardTalks; target: card; signalName: "talkItThrough" }
    SignalSpy { id: cardDismisses; target: card; signalName: "dismiss" }
    SignalSpy { id: cardDiscards; target: card; signalName: "discard" }
    SignalSpy { id: cardInterrupts; target: card; signalName: "interrupt" }
    SignalSpy { id: cardIssueLinks; target: card; signalName: "openIssue" }

    // The agent window's session tabs, as it draws them: a keyed
    // model of the agents' ids, each tab looking its agent up, so a tab
    // (and its turning dot) outlives an agents part update.
    property var agents: []
    property int tabsMade: 0

    KeyedModel {
        id: sessionTabs

        keys: agents.map(a => a.id)
    }

    Row {
        id: sessionStrip

        y: 30
        spacing: Theme.spaceXs

        Repeater {
            id: sessionRepeater

            model: sessionTabs

            Tab {
                required property string key
                readonly property var agent: agents.find(a => a.id === key) ?? null

                label: agent ? agent.title || agent.name : ""
                dotColor: agent && agent.state === "running" ? Theme.accent : Theme.text3
                spinning: !!agent && agent.hosted && agent.state === "running"
                Component.onCompleted: tabsMade++
            }
        }
    }

    function sessionAgent(id, state, extra) {
        return Object.assign({ id: id, name: id, title: "Session " + id, hosted: true, state: state }, extra ?? {});
    }

    function sessionTabsShown() {
        const out = [];
        for (let i = 0; i < sessionRepeater.count; i++)
            out.push(sessionRepeater.itemAt(i));
        return out;
    }

    // The visible text, in tree order.
    function texts(item, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if ((child instanceof Text || child instanceof TextEdit) && child.text !== "")
                out.push(child.text);
            texts(child, out);
        }
        return out;
    }

    function find(item, name) {
        for (const child of item.children) {
            if (child.objectName === name && child.visible)
                return child;
            const found = find(child, name);
            if (found)
                return found;
        }
        return null;
    }

    function all(item, name, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child.objectName === name)
                out.push(child);
            all(child, name, out);
        }
        return out;
    }

    function snapshot() {
        return {
            takenAt: 1000,
            projectName: "strata",
            branch: "main",
            commits: [],
            sessions: [
                { agent: "claude-code:a", title: "Toast deny test", state: "running", branch: "toast", brief: "Check the toast's Deny path.\nAnd folding.", diff: { files: 2, insertions: 84, deletions: 12 }, lastActivity: 900 },
                { agent: "claude-code:b", title: "Old title", state: "done", branch: "bump", brief: null, diff: null, lastActivity: 800 },
                { agent: "claude-code:gone", title: "Forgotten", state: "idle", branch: "gone", brief: "<b>not markup</b>", diff: null, lastActivity: 700 }
            ],
            sessionsTotal: 4,
            ideas: [],
            ideasTotal: 0,
            orphans: [],
            orphansTotal: 0
        };
    }

    TestCase {
        name: "IntakeTab"
        when: windowShown

        function init() {
            projectClicks.clear();
            projectMenus.clear();
            projectCloses.clear();
            sessionCloses.clear();
            sessionMenus.clear();
            opens.clear();
            resumes.clear();
            drops.clear();
            starts.clear();
            backgroundStarts.clear();
            talks.clear();
            parks.clear();
            modeClicks.clear();
            snapModeClicks.clear();
            toggles.clear();
            picks.clear();
            issueCards.clear();
            issueStarts.clear();
            issueUrls.clear();
            issueSessions.clear();
            issueLabels.clear();
            issueRefreshes.clear();
            cardTalks.clear();
            cardDismisses.clear();
            cardDiscards.clear();
            cardInterrupts.clear();
            cardIssueLinks.clear();
            approves.clear();
            declines.clear();
            writeUrls.clear();
            sessionStarts.clear();
            sessionEdits.clear();
            sessionOpens.clear();
            messageSends.clear();
            messageDeclines.clear();
            messageOpens.clear();
        }

        // Whatever a test moved on top goes back, even if it failed.
        function cleanup() {
            hideIssues();
            card.y = 400;
            card.z = 0;
            card.issue = 0;
            card.issueUrl = "";
            card.fromSession = false;
            card.busy = false;
            card.starting = false;
            card.visible = true;
            writeCard.write = null;
            writeCard.receipt = null;
            writeCard.error = "";
            writeCard.approving = false;
            writeCard.sessionAgent = "";
            writeCard.startingSession = false;
            messageCard.message = null;
            messageCard.receipt = null;
            messageCard.error = "";
            messageCard.sending = false;
        }

        // ---- The message card (#375) ----

        function test_a_message_is_sent_as_edited() {
            const drawer = messageTarget("claude-code:a", "Drawer: group rows", "drawer", false);
            const pairing = messageTarget("claude-code:t", "Bluetooth pairing", "pairing", true);
            messageCard.message = { id: 1, to: drawer, text: "<b>The API</b> changed.", targets: [pairing, drawer], mark: "Sent by intake. It is information.", proposedAt: 1 };
            const shown = texts(messageCard, []);
            verify(shown.indexOf("Message session") >= 0, shown);
            verify(shown.indexOf("Drawer: group rows") >= 0, shown);
            verify(shown.indexOf("drawer") >= 0, shown);
            verify(shown.indexOf("running · takes it mid-turn") >= 0, shown);
            // Plain text, as it would arrive, with strata's line under it.
            compare(find(messageCard, "text").textFormat, TextEdit.PlainText);
            compare(find(messageCard, "text").text, "<b>The API</b> changed.");
            compare(find(messageCard, "mark").text, "strata adds: Sent by intake. It is information.");
            compare(find(messageCard, "hidden"), null);
            compare(find(messageCard, "more"), null);
            // Another recipient: the list shows the project's sessions,
            // a terminal one tagged.
            compare(find(messageCard, "targets"), null);
            messageCard.picking = true;
            const listed = texts(find(messageCard, "targets"), []);
            verify(listed.indexOf("Bluetooth pairing") >= 0, listed);
            verify(listed.indexOf("terminal") >= 0, listed);
            messageCard.pick("claude-code:t");
            compare(find(messageCard, "targets"), null);
            find(messageCard, "text").text = "The API changed: ids now.";
            find(messageCard, "send").clicked();
            compare(messageSends.count, 1);
            compare(messageSends.signalArguments[0][0], "claude-code:t");
            compare(messageSends.signalArguments[0][1], "The API changed: ids now.");
            // The same message again keeps the edits; a new one replaces them.
            messageCard.message = Object.assign({}, messageCard.message);
            compare(find(messageCard, "text").text, "The API changed: ids now.");
            messageCard.message = { id: 2, to: drawer, text: "Rebase.", targets: [drawer], mark: "", proposedAt: 2 };
            compare(find(messageCard, "text").text, "Rebase.");
            // One session: nothing to change.
            compare(find(messageCard, "change"), null);
        }

        function test_a_message_says_what_was_taken_out() {
            const drawer = messageTarget("claude-code:a", "Drawer", "drawer", false);
            messageCard.message = { id: 4, to: drawer, text: "Hi", hidden: 2, targets: [drawer], mark: "", proposedAt: 4 };
            compare(find(messageCard, "hidden").text, "2 characters that cannot be seen were taken out.");
            // The user's own: shown without them, and sent only once more.
            find(messageCard, "text").text = " a\u200Bb";
            find(messageCard, "send").clicked();
            const refusal = { code: -32602, message: "no", data: { reason: "hidden_chars", hidden: 1, text: "ab" } };
            messageCard.refuse(4, messageSends.signalArguments[0][1], refusal);
            compare(find(messageCard, "text").text, "ab");
            verify(find(messageCard, "error").text.startsWith("1 character that cannot be seen was taken out of your text. Nothing has gone yet"));
            compare(messageSends.count, 1);
            find(messageCard, "send").clicked();
            compare(messageSends.signalArguments[1][1], "ab");
            // A refusal of another card's text, or of text changed since.
            find(messageCard, "text").text = "mine";
            messageCard.error = "";
            messageCard.refuse(3, "mine", refusal);
            compare(messageCard.error, "");
            messageCard.refuse(4, "ab", refusal);
            compare(find(messageCard, "text").text, "mine");
            messageCard.refuse(4, "mine", { code: -32602, message: "pick another" });
            compare(find(messageCard, "text").text, "mine");
            compare(messageCard.error, "pick another");
        }

        function test_long_text_says_that_it_scrolls() {
            const long = Array(31).join("line\n") + "end";
            const drawer = messageTarget("claude-code:a", "Drawer", "drawer", false);
            messageCard.message = { id: 5, to: drawer, text: long, hidden: 0, targets: [drawer], mark: "", proposedAt: 5 };
            tryVerify(() => find(messageCard, "more") !== null);
            compare(find(messageCard, "more").text, "31 lines: scroll to read all of it");
            writeCard.write = { id: 8, repo: "o/r", kind: "create", title: Array(40).join("title "), body: long, labels: [], hidden: 0, proposedAt: 8 };
            tryVerify(() => find(writeCard, "more") !== null);
            compare(find(writeCard, "more").text, "31 lines: scroll to read all of it");
            // A title too long for its field shows whole under it.
            compare(find(writeCard, "wholeTitle").text, find(writeCard, "title").text);
            writeCard.write = { id: 9, repo: "o/r", kind: "create", title: "T", body: "b", labels: [], hidden: 0, proposedAt: 9 };
            tryVerify(() => find(writeCard, "more") === null && find(writeCard, "wholeTitle") === null);
        }

        function test_an_empty_message_cannot_be_sent() {
            const drawer = messageTarget("claude-code:a", "Drawer", "drawer", false);
            messageCard.message = { id: 3, to: drawer, text: "Hi", targets: [drawer], mark: "", proposedAt: 3 };
            find(messageCard, "text").text = "  ";
            find(messageCard, "send").clicked();
            compare(messageSends.count, 0);
            find(messageCard, "text").text = "Hi";
            // Sending: no second Send, no Decline.
            messageCard.sending = true;
            compare(find(messageCard, "send").label, "Sending…");
            find(messageCard, "send").clicked();
            find(messageCard, "decline").clicked();
            compare(messageSends.count, 0);
            compare(messageDeclines.count, 0);
            messageCard.sending = false;
            find(messageCard, "decline").clicked();
            compare(messageDeclines.count, 1);
            messageCard.error = "that session is not open in this project any more: pick another";
            verify(texts(messageCard, []).indexOf("that session is not open in this project any more: pick another") >= 0);
        }

        function test_the_message_receipt_folds_the_card() {
            messageCard.receipt = { status: "sent", text: "Sent to \"Drawer\"", agent: "claude-code:a" };
            compare(find(messageCard, "send"), null);
            compare(find(messageCard, "receiptText").text, "Sent to \"Drawer\"");
            compare(find(messageCard, "receiptText").color, Theme.ok);
            find(messageCard, "openSession").clicked();
            compare(messageOpens.signalArguments[0][0], "claude-code:a");
            messageCard.receipt = { status: "failed", text: "Not sent to \"Drawer\": no such session", agent: "claude-code:a" };
            compare(find(messageCard, "receiptText").color, Theme.error);
            compare(find(messageCard, "openSession"), null);
            messageCard.receipt = { status: "declined", text: "Declined: message to \"Drawer\"", agent: null };
            compare(find(messageCard, "openSession"), null);
        }

        // ---- The GitHub write card ----

        function test_a_new_issue_is_approved_as_edited() {
            writeCard.write = { id: 1, repo: "o/r", kind: "create", title: "Drawer: group rows", body: "<b>Goal</b>: group.", labels: ["ui", "size: S"], proposedAt: 1 };
            verify(texts(writeCard, []).indexOf("File issue · o/r") >= 0);
            compare(find(writeCard, "body").textFormat, TextEdit.PlainText);
            compare(find(writeCard, "body").text, "<b>Goal</b>: group.");
            find(writeCard, "title").text = "Drawer: group rows by project";
            writeCard.removeLabel("size: S");
            find(writeCard, "approve").clicked();
            compare(approves.count, 1);
            compare(approves.signalArguments[0][0], {
                title: "Drawer: group rows by project",
                body: "<b>Goal</b>: group.",
                labels: ["ui"]
            });
            // The same write again keeps the edits; a new one replaces them.
            writeCard.write = Object.assign({}, writeCard.write);
            compare(find(writeCard, "title").text, "Drawer: group rows by project");
            writeCard.write = { id: 2, repo: "o/r", kind: "create", title: "Other", body: "b", labels: [], proposedAt: 2 };
            compare(find(writeCard, "title").text, "Other");
            compare(find(writeCard, "labels"), null);
            // An empty title cannot be approved.
            find(writeCard, "title").text = " ";
            find(writeCard, "approve").clicked();
            compare(approves.count, 1);
            find(writeCard, "decline").clicked();
            compare(declines.count, 1);
        }

        function test_a_write_says_what_was_taken_out() {
            writeCard.write = { id: 7, repo: "o/r", kind: "create", title: "T", body: "b", labels: [], hidden: 1, proposedAt: 7 };
            compare(find(writeCard, "hidden").text, "1 character that cannot be seen was taken out.");
            find(writeCard, "title").text = "T\u200B";
            find(writeCard, "approve").clicked();
            writeCard.refuse(7, approves.signalArguments[0][0], { code: -32602, message: "no", data: { reason: "hidden_chars", hidden: 2, title: "T", body: "b" } });
            compare(find(writeCard, "title").text, "T");
            compare(find(writeCard, "body").text, "b");
            verify(writeCard.error.startsWith("2 characters that cannot be seen were taken out of your text."));
            compare(approves.count, 1);
        }

        function test_an_edit_shows_and_sends_only_what_changes() {
            writeCard.write = { id: 3, repo: "o/r", kind: "update", issue: Object.assign(issueRef(40, { title: "Old title" }), { body: "Old.", labels: ["ui", "needs design"] }), title: "New title", body: null, labels: ["ui", "size: M"], proposedAt: 3 };
            const shown = texts(writeCard, []);
            verify(shown.indexOf("Edit issue #40 · o/r") >= 0, shown);
            verify(shown.indexOf("#40  open  Old title") >= 0, shown);
            compare(find(writeCard, "oldTitle").text, "Old title");
            compare(find(writeCard, "title").text, "New title");
            compare(find(writeCard, "body"), null);
            verify(shown.indexOf("+ size: M") >= 0, shown);
            verify(shown.indexOf("− needs design") >= 0, shown);
            verify(shown.indexOf("ui") >= 0, shown);
            find(writeCard, "approve").clicked();
            compare(approves.signalArguments[0][0], { title: "New title" });
        }

        function test_a_duplicates_close_has_nothing_to_edit() {
            writeCard.write = { id: 4, repo: "o/r", kind: "close_duplicate", target: issueRef(41), original: issueRef(43, { pull: true, state: "closed" }), comment: "Duplicate of #43", proposedAt: 4 };
            compare(find(writeCard, "title"), null);
            compare(find(writeCard, "body"), null);
            const shown = texts(writeCard, []);
            verify(shown.indexOf("#41  open  Issue 41") >= 0, shown);
            verify(shown.indexOf("#43  closed  Issue 43  (pull request)") >= 0, shown);
            verify(find(writeCard, "comment").text.startsWith("Duplicate of #43"));
            compare(find(writeCard, "approve").label, "Close #41");
            find(writeCard, "approve").clicked();
            compare(approves.signalArguments[0][0], {});
            // Approving: no second approve, no decline.
            writeCard.approving = true;
            compare(find(writeCard, "approve").label, "Posting…");
            find(writeCard, "approve").clicked();
            find(writeCard, "decline").clicked();
            compare(approves.count, 1);
            compare(declines.count, 0);
            writeCard.approving = false;
            writeCard.error = "#41 is closed (completed) already: nothing was written";
            verify(texts(writeCard, []).indexOf("#41 is closed (completed) already: nothing was written") >= 0);
        }

        function test_the_receipt_folds_the_card() {
            writeCard.receipt = { ok: true, text: "Filed #352 \"Drawer\"", url: "https://github.com/o/r/issues/352", number: 352 };
            compare(find(writeCard, "approve"), null);
            compare(find(writeCard, "receiptText").text, "Filed #352 \"Drawer\"");
            compare(find(writeCard, "receiptText").color, Theme.ok);
            writeCard.receipt = { ok: false, text: "Commented, but did not close it", url: null, number: 41 };
            compare(find(writeCard, "receiptText").color, Theme.error);
            compare(find(writeCard, "receiptLink"), null);
            // An edit's or a close's receipt offers no session.
            compare(find(writeCard, "startSession"), null);
            compare(find(writeCard, "editSession"), null);
        }

        // A filed issue's receipt starts a session for it, or opens its
        // card first; once one is open, it goes there instead (#383).
        function test_a_filed_issue_offers_a_session() {
            writeCard.receipt = { ok: true, text: "Filed #352 \"Drawer\"", url: "https://github.com/o/r/issues/352", number: 352, created: true, repo: "o/r" };
            verify(texts(writeCard, []).indexOf("open on GitHub ↗") >= 0);
            compare(find(writeCard, "startSession").label, "Start session");
            find(writeCard, "startSession").clicked();
            compare(sessionStarts.count, 1);
            compare(sessionStarts.signalArguments[0][0], 352);
            compare(sessionStarts.signalArguments[0][1], "o/r");
            find(writeCard, "editSession").clicked();
            compare(sessionEdits.count, 1);
            compare(sessionEdits.signalArguments[0][0], 352);

            // Under way: no second start, and no card to edit meanwhile.
            writeCard.startingSession = true;
            compare(find(writeCard, "startSession").label, "Starting…");
            find(writeCard, "startSession").clicked();
            compare(sessionStarts.count, 1);
            compare(find(writeCard, "editSession"), null);

            // Started: the session, not another.
            writeCard.startingSession = false;
            writeCard.sessionAgent = "a-352";
            compare(find(writeCard, "startSession"), null);
            compare(find(writeCard, "editSession"), null);
            find(writeCard, "openSession").clicked();
            compare(sessionOpens.count, 1);
            compare(sessionOpens.signalArguments[0][0], "a-352");

            // A labels-dropped filing (ok: false) is still a new issue.
            writeCard.sessionAgent = "";
            writeCard.receipt = Object.assign({}, writeCard.receipt, { ok: false });
            verify(find(writeCard, "startSession") !== null);
        }

        // ---- The tab ----

        function test_the_project_tab_is_a_tab_without_a_close() {
            project.on = true;
            session.on = false;
            // Selected, both show ⋯ for the menu; the project tab never ×.
            verify(texts(project, []).indexOf("⋯") >= 0);
            verify(texts(session, []).indexOf("×") >= 0);
            project.on = false;
            session.on = true;
            compare(texts(project, []), ["strata"]);
            verify(texts(session, []).indexOf("⋯") >= 0);
            // Selected the same way as a session tab, tinted by the project.
            mouseMove(bar, bar.width + 50, 5);
            project.on = true;
            verify(project.color.a > 0);
            project.on = false;
            compare(project.color.a, 0);

            mouseClick(project, Theme.spaceM + 2, project.height / 2);
            compare(projectClicks.count, 1);
            mouseClick(project, Theme.spaceM + 2, project.height / 2, Qt.RightButton);
            compare(projectMenus.count, 1);
            // Its right end is no close button.
            mouseClick(project, project.width - 3, project.height / 2);
            compare(projectCloses.count, 0);
            compare(projectClicks.count, 2);

            // × on an unselected session closes it; ⋯ on the selected one
            // opens its menu.
            session.on = false;
            mouseClick(session, session.width - Theme.spaceS, session.height / 2);
            compare(sessionCloses.count, 1);
            session.on = true;
            mouseClick(session, session.width - Theme.spaceS, session.height / 2);
            compare(sessionMenus.count, 1);
        }

        function test_the_badge_shows_only_when_set() {
            project.on = false;
            project.badge = "transparent";
            compare(find(project, "badge"), null);
            project.badge = Theme.attention;
            verify(find(project, "badge") !== null);
            project.badge = "transparent";
        }

        // ---- The blank tab ----

        function test_in_flight_rows_follow_the_agents_part() {
            snap.agents = [
                { id: "claude-code:a", title: "Toast deny test", state: "running" },
                { id: "claude-code:b", title: "Bump deps", state: "done", awaitingReview: true }
            ];
            snap.ideas = [];
            snap.snapshot = snapshot();
            const t = texts(snap, []);
            verify(t.indexOf("In flight  4") >= 0, t);
            verify(t.indexOf("Toast deny test") >= 0);
            verify(t.indexOf("working ·") >= 0);
            verify(t.indexOf("+84") >= 0 && t.indexOf("-12") >= 0);
            // The brief's first line only.
            verify(t.indexOf("Check the toast's Deny path.") >= 0);
            // The live title and state, not the snapshot's.
            verify(t.indexOf("Bump deps") >= 0 && t.indexOf("Old title") < 0);
            verify(t.indexOf("done · review") >= 0);
            // Plain text, as written.
            verify(t.indexOf("<b>not markup</b>") >= 0);
            verify(t.indexOf("and 1 more") >= 0);

            const rows = all(snap, "session", []);
            compare(rows.length, 3);
            const row = id => rows.find(r => r.modelData.agent === id);
            // Laid out first: Column places its rows when it polishes.
            waitForRendering(snap);
            mouseClick(row("claude-code:a"), 10, 5);
            compare(opens.count, 1);
            compare(opens.signalArguments[0][0], "claude-code:a");
            // A session no longer in the agents part has no tab to open.
            mouseClick(row("claude-code:gone"), 10, 5);
            compare(opens.count, 1);
        }

        function test_parked_ideas_have_resume_and_drop_when_they_have_an_id() {
            snap.now = 10 * 86400000;
            snap.snapshot = snapshot();
            snap.ideas = [
                { id: 7, title: "Per-project spend caps", brief: "Warn, then pause.\nMore.", touchedAt: 86400000 },
                { title: "No id yet", brief: null, touchedAt: 8 * 86400000 }
            ];
            const t = texts(snap, []);
            verify(t.indexOf("Parked ideas  2") >= 0, t);
            verify(t.indexOf("Per-project spend caps") >= 0);
            verify(t.indexOf("9d") >= 0 && t.indexOf("2d") >= 0);
            verify(t.indexOf("Warn, then pause.") >= 0);
            const resume = all(snap, "resume", []);
            const drop = all(snap, "drop", []);
            compare(resume.length, 1);
            compare(drop.length, 1);
            resume[0].clicked();
            drop[0].clicked();
            compare(resumes.signalArguments[0][0], 7);
            compare(drops.signalArguments[0][0], 7);
        }

        function test_no_snapshot_yet() {
            snap.snapshot = null;
            snap.ideas = [];
            const t = texts(snap, []);
            verify(t.indexOf("Reading the project…") >= 0, t);
        }

        function test_the_blank_tab_shows_the_project_default_mode() {
            snap.snapshot = snapshot();
            snap.projectName = "strata";
            snap.defaultMode = "";
            let t = texts(snap, []);
            verify(t.indexOf("New sessions in strata follow Claude Code's settings · ") >= 0, t);
            compare(find(snap, "defaultModeLink").text, "set a project default");
            snap.defaultMode = "Auto";
            t = texts(snap, []);
            verify(t.indexOf("New sessions in strata start in Auto, the project's default · ") >= 0, t);
            const link = find(snap, "defaultModeLink");
            compare(link.text, "change");
            // Inside the panel, under the hint.
            verify(link.mapToItem(snap, 0, 0).y + link.height <= snap.implicitHeight);
            waitForRendering(snap);
            mouseClick(link, 2, 2);
            compare(snapModeClicks.count, 1);
            compare(snapModeClicks.signalArguments[0][0], link);
            snap.defaultMode = "";
        }

        function test_a_long_default_mode_line_keeps_its_link_in_view() {
            snap.snapshot = snapshot();
            snap.projectName = "customer-onboarding-dashboard-v2-with-a-very-long-name";
            snap.defaultMode = "Auto";
            snap.width = 500;
            waitForRendering(snap);
            const line = find(snap, "defaultModeLine");
            const link = find(snap, "defaultModeLink");
            const left = line.mapToItem(snap, 0, 0).x;
            const right = link.mapToItem(snap, link.width, 0).x;
            verify(left >= 0, "line starts at " + left);
            verify(right <= snap.width, "link ends at " + right);
            compare(find(snap, "defaultMode").truncated, true);
            mouseClick(link, 2, 2);
            compare(snapModeClicks.count, 1);
            snap.width = 900;
            snap.projectName = "strata";
            snap.defaultMode = "";
        }

        // ---- The proposal card ----

        function proposal(extra) {
            return Object.assign({
                title: "Drawer: group by project",
                branch: "drawer-group-by-project",
                brief: "Goal: group.\nKnown: Drawer.qml.\nWatch: toasts.\nFirst: propose.",
                model: null,
                proposedAt: 1
            }, extra ?? {});
        }

        function test_start_sends_the_card_as_edited() {
            card.proposal = proposal();
            const title = find(card, "title");
            const branch = find(card, "branch");
            const briefField = find(card, "brief");
            compare(title.text, "Drawer: group by project");
            compare(branch.text, "drawer-group-by-project");
            verify(briefField.text.indexOf("Known: Drawer.qml.") >= 0);
            title.text = "Drawer: by project";
            card.model = "opus";
            find(card, "start").clicked();
            compare(starts.count, 1);
            compare(starts.signalArguments[0][0], "Drawer: by project");
            compare(starts.signalArguments[0][1], "drawer-group-by-project");
            compare(starts.signalArguments[0][2], "Goal: group.\nKnown: Drawer.qml.\nWatch: toasts.\nFirst: propose.");
            compare(starts.signalArguments[0][3], "opus");
        }

        function test_the_cards_mode_is_the_project_default() {
            card.proposal = proposal({ proposedAt: 8 });
            card.defaultMode = "";
            const chip = find(card, "mode");
            compare(chip.label, "Claude Code's settings");
            compare(find(card, "modeAbout").text, "the project's default for new sessions · not this conversation");
            card.defaultMode = "Auto";
            compare(chip.label, "Auto");
            chip.clicked();
            compare(modeClicks.count, 1);
            compare(modeClicks.signalArguments[0][0], chip);
            // Start sends no mode of its own: the session takes the default.
            find(card, "start").clicked();
            compare(starts.signalArguments[0].length, 4);
            compare(card.mode, "");
            card.defaultMode = "";
        }

        function test_a_proposal_to_design_first_starts_in_plan_mode() {
            modeClicks.clear();
            card.proposal = proposal({ proposedAt: 9, mode: "plan" });
            const chip = find(card, "mode");
            compare(card.mode, "plan");
            compare(chip.label, "Plan · proposed");
            compare(find(card, "modeAbout").text, "designs first; builds once you approve · click for the project's default");
            compare(find(card, "designFirst"), null);
            // A click goes back to the project's default for this session,
            // without the project menu; "design first" picks plan again.
            chip.clicked();
            compare(card.mode, "");
            compare(modeClicks.count, 0);
            verify(card.edited);
            verify(find(card, "designFirst").visible);
            find(card, "designFirst").clicked();
            compare(card.mode, "plan");
            verify(!card.edited);
            // A new proposal without it is back on the default.
            card.proposal = proposal({ proposedAt: 10 });
            compare(card.mode, "");
        }

        function test_the_same_proposal_again_keeps_the_edits() {
            card.proposal = proposal({ proposedAt: 2 });
            const title = find(card, "title");
            title.text = "Edited";
            // The part sends a new object when anything in it changes.
            card.proposal = proposal({ proposedAt: 2 });
            compare(title.text, "Edited");
            // A new proposal replaces them.
            card.proposal = proposal({ proposedAt: 3, title: "Another" });
            compare(title.text, "Another");
        }

        function test_ctrl_enter_starts_and_an_empty_field_does_not() {
            card.proposal = proposal({ proposedAt: 4 });
            const branch = find(card, "branch");
            branch.forceActiveFocus();
            keyClick(Qt.Key_Return, Qt.ControlModifier);
            compare(starts.count, 1);
            branch.text = "";
            keyClick(Qt.Key_Return, Qt.ControlModifier);
            find(card, "start").clicked();
            compare(starts.count, 1);
            // Under way: no second Start.
            branch.text = "x";
            card.starting = true;
            find(card, "start").clicked();
            compare(starts.count, 1);
            card.starting = false;
        }

        function test_in_background_sends_the_card_as_edited() {
            card.issue = 0;
            card.proposal = proposal({ proposedAt: 30 });
            const title = find(card, "title");
            title.text = "Drawer: in the background";
            card.model = "sonnet";
            const button = find(card, "startInBackground");
            compare(button.label, "In background  Ctrl+Shift+Enter");
            button.clicked();
            compare(starts.count, 0);
            compare(backgroundStarts.count, 1);
            compare(Array.from(backgroundStarts.signalArguments[0]), ["Drawer: in the background", "drawer-group-by-project", "Goal: group.\nKnown: Drawer.qml.\nWatch: toasts.\nFirst: propose.", "sonnet"]);
            // Ctrl+Shift+Enter in any field does the same; Ctrl+Enter alone
            // is still Start.
            find(card, "brief").forceActiveFocus();
            keyClick(Qt.Key_Return, Qt.ControlModifier | Qt.ShiftModifier);
            compare(backgroundStarts.count, 2);
            compare(starts.count, 0);
            keyClick(Qt.Key_Return, Qt.ControlModifier);
            compare(starts.count, 1);
            compare(backgroundStarts.count, 2);
            // Not with a field empty, nor while a start is under way.
            title.text = "";
            button.clicked();
            keyClick(Qt.Key_Return, Qt.ControlModifier | Qt.ShiftModifier);
            compare(backgroundStarts.count, 2);
            title.text = "x";
            card.starting = true;
            button.clicked();
            compare(backgroundStarts.count, 2);
            card.starting = false;
            // An issue's card has it too.
            card.issue = 257;
            card.proposal = proposal({ proposedAt: 31, title: "Projects: default model" });
            find(card, "startInBackground").clicked();
            compare(backgroundStarts.signalArguments[2][0], "Projects: default model");
            card.issue = 0;
        }

        function test_a_narrow_card_drops_the_keys_from_its_buttons() {
            card.issue = 257;
            card.proposal = proposal({ proposedAt: 32 });
            const start = find(card, "start");
            const background = find(card, "startInBackground");
            const park = find(card, "park");
            compare(start.label, "Start  Ctrl+Enter");
            card.width = 420;
            compare(start.label, "Start");
            compare(background.label, "In background");
            waitForRendering(card);
            // The buttons still fit inside the card.
            const right = park.mapToItem(card, park.width, 0).x;
            verify(right <= card.width - Theme.spaceL, right + " in " + card.width);
            card.width = 900;
            compare(background.label, "In background  Ctrl+Shift+Enter");
            card.issue = 0;
        }

        function test_keep_talking_park_and_the_error() {
            card.proposal = proposal({ proposedAt: 5 });
            find(card, "keepTalking").clicked();
            find(card, "park").clicked();
            compare(talks.count, 1);
            compare(parks.count, 1);
            compare(find(card, "error"), null);
            card.error = "branch drawer-group-by-project is taken";
            verify(texts(card, []).indexOf("branch drawer-group-by-project is taken") >= 0);
            // A new proposal clears it.
            card.proposal = proposal({ proposedAt: 6 });
            compare(card.error, "");
        }

        function test_esc_closes_the_proposal_as_the_reply_box_does() {
            card.proposal = proposal({ proposedAt: 40 });
            // From a field: closed (discard), not kept open with the
            // keyboard handed back.
            find(card, "brief").forceActiveFocus();
            keyClick(Qt.Key_Escape);
            compare(cardDiscards.count, 1);
            compare(talks.count, 0);
            compare(cardDismisses.count, 0);
            // From anywhere else (the window calls esc()): the same.
            verify(card.esc());
            compare(cardDiscards.count, 2);
            // The orchestrator's turn runs: Esc interrupts it, the card
            // stays, from a field as from outside.
            card.busy = true;
            find(card, "title").forceActiveFocus();
            keyClick(Qt.Key_Escape);
            verify(card.esc());
            compare(cardInterrupts.count, 2);
            compare(cardDiscards.count, 2);
            card.busy = false;
            // Its Start under way: nothing, so the window can fall through.
            card.starting = true;
            verify(!card.esc());
            keyClick(Qt.Key_Escape);
            compare(cardDiscards.count, 2);
            card.starting = false;
            // No card shown: nothing to close.
            card.visible = false;
            verify(!card.esc());
            card.visible = true;
            compare(cardDiscards.count, 2);
            // An issue's card is dismissed instead.
            card.issue = 257;
            card.proposal = proposal({ proposedAt: 41 });
            verify(card.esc());
            compare(cardDismisses.count, 1);
            compare(cardDiscards.count, 2);
            card.issue = 0;
        }

        function test_esc_in_an_edited_card_only_leaves_the_field() {
            card.proposal = proposal({ proposedAt: 42 });
            verify(!card.edited);
            const briefField = find(card, "brief");
            briefField.text = "Goal: changed.";
            verify(card.edited);
            // The first Esc, in the field: the keyboard goes back, the card
            // (and the edits) stay.
            briefField.forceActiveFocus();
            keyClick(Qt.Key_Escape);
            compare(talks.count, 1);
            compare(cardDiscards.count, 0);
            compare(briefField.text, "Goal: changed.");
            // The next, from the reply box: closed.
            verify(card.esc());
            compare(cardDiscards.count, 1);
            // A model picked is an edit too; picked back, it is not.
            card.proposal = proposal({ proposedAt: 43 });
            card.model = "opus";
            verify(card.edited);
            card.model = "";
            verify(!card.edited);
            // An issue's card, edited: the same.
            card.issue = 257;
            card.proposal = proposal({ proposedAt: 44 });
            find(card, "title").text = "Projects: a default";
            find(card, "title").forceActiveFocus();
            keyClick(Qt.Key_Escape);
            compare(talks.count, 2);
            compare(cardDismisses.count, 0);
            // While a turn runs or a prompt is on its way, Esc in an edited
            // field interrupts as the reply box does; the card stays.
            card.busy = true;
            keyClick(Qt.Key_Escape);
            compare(cardInterrupts.count, 1);
            compare(talks.count, 2);
            compare(cardDismisses.count, 0);
            card.busy = false;
            card.issue = 0;
        }

        function test_the_card_is_plain_text() {
            card.proposal = proposal({ proposedAt: 7, title: "<b>bold</b>", brief: "<img src=x>" });
            compare(find(card, "brief").textFormat, TextEdit.PlainText);
            compare(find(card, "brief").text, "<img src=x>");
            compare(find(card, "title").text, "<b>bold</b>");
        }

        // ---- A brief from intake ----

        function test_a_long_brief_folds() {
            brief.text = "Goal: group by project.\nKnown: a.\n\nWatch: b.\nFirst: c.";
            brief.open = false;
            let t = texts(brief, []);
            verify(t.indexOf("brief · from project intake") >= 0, t);
            verify(t.indexOf("Goal: group by project.") >= 0);
            verify(t.indexOf("… 3 more lines") >= 0);
            // On top, inside the offscreen screen.
            brief.y = 0;
            brief.z = 5;
            waitForRendering(brief);
            mouseClick(find(brief, "fold"), 2, 2);
            compare(toggles.count, 1);
            brief.open = true;
            compare(find(brief, "briefText").text, brief.text);
            brief.text = "One line.";
            brief.open = false;
            compare(find(brief, "fold"), null);
            compare(find(brief, "briefText").text, "One line.");
        }

        // With its blocks (strata-core's markdown), folded to the first.
        function test_a_brief_is_markdown() {
            brief.text = "Goal: **group** by project.\nKnown: a.\n\nWatch: b.";
            brief.blocks = [
                { type: "paragraph", markup: "Goal: <b>group</b> by project.<br>Known: a." },
                { type: "paragraph", markup: "Watch: b." }
            ];
            brief.truncated = true;
            brief.open = false;
            // Folded: its first line, as typed.
            compare(find(brief, "briefMarkdown"), null);
            compare(find(brief, "briefText").text, "Goal: **group** by project.");
            verify(texts(brief, []).indexOf("… 2 more lines") >= 0, texts(brief, []));
            compare(find(brief, "briefCut"), null);
            brief.open = true;
            const md = find(brief, "briefMarkdown");
            verify(md !== null);
            compare(find(brief, "briefText"), null);
            compare(md.blocks.length, 2);
            verify(find(brief, "briefCut") !== null);
            tryVerify(() => md.naturalWidth > 0);
            verify(brief.width < brief.maxWidth, brief.width);
            brief.blocks = [];
            brief.truncated = false;
            brief.open = false;
        }

        // ---- The tab's menu ----

        function test_the_project_tabs_menu_has_close_conversation_and_park() {
            menu.started = true;
            menu.show({ id: "claude-code:i", hosted: true, intake: true }, Qt.point(0, 0));
            compare(menu.items.map(i => i.label), ["Close conversation", "Park"]);
            menu.pick(1);
            compare(picks.count, 1);
            compare(picks.signalArguments[0][0], "park");
            // Nothing to end on a blank conversation.
            menu.started = false;
            menu.show({ id: "claude-code:i", hosted: true, intake: true }, Qt.point(0, 0));
            menu.pick(0);
            menu.pick(1);
            compare(picks.count, 1);
            menu.close();
            // A session's menu is as it was.
            menu.show({ id: "claude-code:s", hosted: true, worktree: "/w" }, Qt.point(0, 0));
            compare(menu.items.map(i => i.label), ["Stop", "Close", "Rename…", "Open design…", "Delete…"]);
            menu.close();
        }

        // ---- Open issues ----

        function issue(n, title, extra) {
            return Object.assign({
                number: n,
                title: title,
                url: "https://github.com/o/r/issues/" + n,
                labels: [
                    { name: "enhancement", color: "a2eeef" },
                    { name: "area: agents", color: "cba6f7" }
                ],
                comments: 0,
                plusOne: 0,
                createdAt: 0,
                updatedAt: 0,
                pulls: [],
                taken: null
            }, extra ?? {});
        }

        function issueList() {
            return {
                repo: "o/r",
                total: 9,
                fetchedAt: 0,
                stale: null,
                issues: [
                    issue(261, "Overlay: agenda under the clock", { comments: 4, plusOne: 3, labels: [{ name: "enhancement", color: "a2eeef" }, { name: "area: overlay", color: "89b4fa" }, { name: "size: L", color: "javascript" }] }),
                    issue(260, "<b>not markup</b>"),
                    issue(259, "Agents: fork a session"),
                    issue(257, "Projects: default model", { taken: { kind: "session", agent: "claude-code:s", title: "Default model", state: "done" } }),
                    issue(246, "Diff review: open a pull request", { taken: { kind: "pull", number: 263, url: "https://github.com/o/r/pull/263" } })
                ]
            };
        }

        function showIssues() {
            issues.error = null;
            issues.loading = false;
            issues.label = "";
            issues.now = 3 * 3600 * 1000;
            issues.list = issueList();
            issues.chipLabels = [
                { name: "enhancement", color: "a2eeef", count: 5 },
                { name: "area: agents", color: "cba6f7", count: 4 },
                { name: "area: overlay", color: "89b4fa", count: 1 }
            ];
            issues.chipTotal = 5;
            issues.x = 0;
            issues.y = 0;
            issues.z = 10;
            // The pointer away from the rows: nothing hovered.
            mouseMove(issues, issues.width - 1, 1);
            waitForRendering(issues);
        }

        function hideIssues() {
            issues.x = 1000;
            issues.z = 0;
        }

        function test_issues_are_listed_free_first_then_taken() {
            showIssues();
            const rows = all(issues, "issueRow", []);
            compare(rows.map(r => r.issue.number), [261, 260, 259, 257, 246]);
            const t = texts(issues, []);
            verify(t.indexOf("Open issues  9") >= 0, t);
            verify(t.indexOf("o/r") >= 0, t);
            verify(t.indexOf("Taken  2") >= 0, t);
            verify(t.indexOf("in flight · done") >= 0, t);
            verify(t.indexOf("PR #263 open ↗") >= 0, t);
            // Counts and age; zero counts left out.
            verify(t.indexOf("💬 4") >= 0 && t.indexOf("+1 3") >= 0, t);
            verify(t.indexOf("3h") >= 0, t);
            // `enhancement` is on every issue: noise, left out of rows and
            // chips. The chips share `area:`, so it goes.
            verify(t.indexOf("enhancement") < 0, t);
            verify(t.indexOf("area: overlay") >= 0, t);
            compare(all(issues, "labelChip", []).map(c => c.text), ["agents", "overlay"]);
            // A label strata-core cannot filter by gets no chip.
            issues.chipLabels = issues.chipLabels.concat([
                { name: "area: say \"hi\"", color: "", count: 1 },
                { name: "area: back\\slash", color: "", count: 1 },
                { name: "area: " + "x".repeat(50), color: "", count: 1 }
            ]);
            compare(all(issues, "labelChip", []).map(c => c.text), ["agents", "overlay"]);
            // Fewer listed than open: the rest are on GitHub.
            verify(t.indexOf("and 4 more on GitHub ↗") >= 0, t);
            // Plain text, and a label colour that is not one is not used.
            compare(find(rows[1], "issueTitle").textFormat, Text.PlainText);
            compare(find(rows[1], "issueTitle").text, "<b>not markup</b>");
        }

        function test_a_row_opens_its_card_and_hover_shows_start_and_open() {
            showIssues();
            const rows = all(issues, "issueRow", []);
            compare(find(rows[0], "issueStart"), null);
            mouseMove(rows[0], rows[0].width / 2, rows[0].height / 2);
            tryVerify(() => find(rows[0], "issueStart") !== null);
            waitForRendering(issues);
            const start = find(rows[0], "issueStart");
            mouseClick(start, 2, 2);
            compare(issueStarts.count, 1);
            compare(issueStarts.signalArguments[0][0], 261);
            mouseClick(find(rows[0], "issueOpen"), 2, 2);
            compare(issueUrls.count, 1);
            compare(issueUrls.signalArguments[0][0], "https://github.com/o/r/issues/261");
            compare(issueCards.count, 0);
            // The title: its card.
            mouseClick(find(rows[0], "issueTitle"), 2, 2);
            compare(issueCards.count, 1);
            compare(issueCards.signalArguments[0][0], 261);
            // A taken row has Open but no Start; its click goes to what
            // took it.
            mouseMove(rows[3], rows[3].width / 2, rows[3].height / 2);
            tryVerify(() => find(rows[3], "issueOpen") !== null);
            waitForRendering(issues);
            compare(find(rows[3], "issueStart"), null);
            mouseClick(find(rows[3], "issueTitle"), 2, 2);
            compare(issueSessions.count, 1);
            compare(issueSessions.signalArguments[0][0], "claude-code:s");
            mouseClick(find(rows[4], "issueTitle"), 2, 2);
            compare(issueUrls.signalArguments[1][0], "https://github.com/o/r/pull/263");
            compare(issueCards.count, 1);
            // The window scrolls to a row by its number.
            compare(issues.rowOf(259), rows[2]);
            compare(issues.rowOf(1), null);
            hideIssues();
        }

        function test_labels_filter_and_the_header_refreshes() {
            showIssues();
            const chips = all(issues, "labelChip", []);
            mouseClick(chips[1], 2, 2);
            compare(issueLabels.count, 1);
            compare(issueLabels.signalArguments[0][0], "area: overlay");
            mouseClick(find(issues, "issueRefresh"), 1, 1);
            compare(issueRefreshes.count, 1);
            // A label with nothing open.
            issues.label = "area: overlay";
            issues.list = Object.assign(issueList(), { issues: [], total: 0 });
            verify(texts(issues, []).indexOf("None labelled overlay.") >= 0, texts(issues, []));
            hideIssues();
        }

        function test_stale_lists_say_why_and_a_rate_limit_hides_refresh() {
            showIssues();
            issues.now = 2 * 3600 * 1000;
            issues.list = Object.assign(issueList(), { fetchedAt: 3600 * 1000, stale: { reason: "unreachable", message: "x" } });
            compare(find(issues, "issueFreshness").text, "offline · from 1h ago");
            compare(find(issues, "issueFreshness").color, Theme.warn);
            verify(find(issues, "issueRefresh") !== null);
            issues.list = Object.assign(issueList(), { stale: { reason: "rate_limited", message: "x", until: 4 * 3600 * 1000 } });
            verify(find(issues, "issueFreshness").text.startsWith("rate limited until "));
            compare(find(issues, "issueRefresh"), null);
            // The list's clock moves on past the reset: ↻ is back.
            issues.ticked = 5 * 3600 * 1000;
            verify(find(issues, "issueRefresh") !== null);
            issues.ticked = 0;
            hideIssues();
        }

        function test_without_a_list_it_says_why() {
            issues.list = null;
            issues.loading = false;
            const cases = [
                ["no_origin", "This project's origin isn't on github.com, so there are no issues to list.", false],
                ["no_token", "Sign in with gh auth login, or set GITHUB_TOKEN, to list this repository's issues.", true],
                ["refused", "GitHub refused strata's token. It may have expired: sign in again with gh auth login.", true],
                ["no_access", "GitHub doesn't show this repository's issues to this account (private, or issues are turned off).", false],
                ["unreachable", "Can't reach GitHub.", true],
                ["other", "GitHub answered 502", true]
            ];
            for (const [reason, text, retry] of cases) {
                issues.error = { reason: reason, message: "GitHub answered 502" };
                compare(find(issues, "issueError").text, text, reason);
                compare(texts(issues, []).indexOf("Try again") >= 0, retry, reason);
            }
            issues.error = { reason: "rate_limited", message: "x" };
            compare(find(issues, "issueError").text, "GitHub's rate limit is used up.");
            verify(texts(issues, []).indexOf("Try again") >= 0);
            // Until it resets, no retry; once the clock passes it, one.
            issues.now = 1000;
            issues.ticked = 0;
            issues.error = { reason: "rate_limited", message: "x", until: 5000 };
            verify(texts(issues, []).indexOf("Try again") < 0);
            issues.ticked = 6000;
            verify(texts(issues, []).indexOf("Try again") >= 0);
            issues.ticked = 0;
            // Loading: no text, the placeholder rows.
            issues.error = null;
            issues.loading = true;
            compare(find(issues, "issueError"), null);
            compare(texts(issues, []), ["Open issues"]);
            issues.loading = false;
        }

        function test_the_issues_go_under_the_columns() {
            slotted.snapshot = snapshot();
            waitForRendering(slotted);
            verify(slotChild.mapToItem(slotted, 0, 0).y > 60, slotChild.mapToItem(slotted, 0, 0).y);
            const t = texts(slotted, []);
            verify(t.indexOf("Describe something you want to work on, ask about the project, or pick an issue above. Nothing carries over from earlier conversations except what is listed above.") >= 0, t);
            const tall = slotted.implicitHeight;
            slotted.issuesShown = false;
            verify(slotted.implicitHeight < tall - 120);
            verify(!slotChild.visible || !slotChild.parent.visible);
            slotted.issuesShown = true;
        }

        function test_an_issues_card_says_so_and_closes() {
            card.issue = 0;
            card.proposal = proposal({ proposedAt: 20 });
            compare(find(card, "heading").text, "Proposed session");
            compare(find(card, "issueLink"), null);
            card.issue = 257;
            card.issueUrl = "https://github.com/o/r/issues/257";
            card.proposal = proposal({ proposedAt: 21, title: "Projects: default model" });
            compare(find(card, "heading").text, "From issue #257");
            compare(find(card, "keepTalking").label, "Talk it through");
            compare(find(card, "park").label, "Close");
            find(card, "keepTalking").clicked();
            find(card, "park").clicked();
            compare(cardTalks.count, 1);
            compare(cardDismisses.count, 1);
            compare(talks.count, 0);
            compare(parks.count, 0);
            // Esc in a field closes it; Start sends it as edited.
            find(card, "title").forceActiveFocus();
            keyClick(Qt.Key_Escape);
            compare(cardDismisses.count, 2);
            find(card, "start").clicked();
            compare(starts.signalArguments[0][0], "Projects: default model");
            card.y = 0;
            card.z = 10;
            waitForRendering(card);
            mouseClick(find(card, "issueLink"), 2, 2);
            compare(cardIssueLinks.signalArguments[0][0], "https://github.com/o/r/issues/257");
        }

        function test_a_sessions_card_says_so_and_closes_instead_of_parking() {
            card.fromSession = true;
            card.proposal = proposal({ proposedAt: 30, title: "Sounds: per-app volume" });
            compare(find(card, "heading").text, "Proposed session · from this session");
            compare(find(card, "keepTalking").label, "Keep talking");
            compare(find(card, "park").label, "Close");
            find(card, "park").clicked();
            compare(cardDiscards.count, 1);
            compare(parks.count, 0);
            // Esc closes it too, and Start sends it as edited, in the
            // background as well.
            verify(card.esc());
            compare(cardDiscards.count, 2);
            find(card, "start").clicked();
            compare(starts.signalArguments[0][0], "Sounds: per-app volume");
            find(card, "startInBackground").clicked();
            compare(backgroundStarts.count, 1);
        }

        // ---- The session tabs ----

        function test_session_tabs_outlive_agents_updates() {
            failOnWarning(/.*/);
            agents = [sessionAgent("a", "running"), sessionAgent("b", "idle")];
            const made = tabsMade;
            const [a, b] = sessionTabsShown();
            compare(a.label, "Session a");
            verify(a.spinning);
            verify(!b.spinning);
            // The agents part again, fresh objects: a's tool, b's state and
            // title change. The same tabs, updated in place.
            agents = [sessionAgent("a", "running", { tool: "Bash" }), sessionAgent("b", "running", { title: "Renamed" })];
            compare(tabsMade, made);
            compare(sessionTabsShown(), [a, b]);
            verify(b.spinning);
            compare(b.label, "Renamed");
            // A session added: one tab more, the others kept.
            agents = agents.concat([sessionAgent("c", "idle")]);
            compare(tabsMade, made + 1);
            const c = sessionTabsShown()[2];
            compare(sessionTabsShown(), [a, b, c]);
            // Reordered: the same tabs, in the new order, drawn so.
            agents = [agents[2], agents[0], agents[1]];
            compare(tabsMade, made + 1);
            compare(sessionTabsShown(), [c, a, b]);
            waitForRendering(sessionStrip);
            verify(c.x < a.x && a.x < b.x);
            // One closed: its tab goes, without a warning on the way.
            agents = [agents[0], agents[2]];
            compare(sessionTabsShown(), [c, b]);
            compare(tabsMade, made + 1);
            agents = [];
            compare(sessionRepeater.count, 0);
        }
    }
}
