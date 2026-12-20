// The agent window's project tab (#149): the tab itself, the blank tab's
// snapshot, the proposal card, a brief from intake and the tab's menu.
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

    BriefBubble {
        id: brief

        y: 800
        x: 20
        maxWidth: 800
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
    SignalSpy { id: talks; target: card; signalName: "keepTalking" }
    SignalSpy { id: parks; target: card; signalName: "park" }
    SignalSpy { id: modeClicks; target: card; signalName: "modeClicked" }
    SignalSpy { id: snapModeClicks; target: snap; signalName: "defaultModeClicked" }
    SignalSpy { id: toggles; target: brief; signalName: "toggle" }
    SignalSpy { id: picks; target: menu; signalName: "picked" }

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
            talks.clear();
            parks.clear();
            modeClicks.clear();
            snapModeClicks.clear();
            toggles.clear();
            picks.clear();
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
            card.defaultMode = "";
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
