pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Which projects have an agent window open, and which session each shows.
//
// One agent window per project (docs/design.md, Phase 3): a normal window,
// tiled on the project's workspace like a terminal, so it hides and comes
// back with the project. shell.qml makes one AgentWindow per entry in
// `projects`; this singleton only keeps the list and the selected tabs.
//
// Ways in, for every surface that opens a session:
//
//   AgentWindows.toggle()                  // the bind: the focused project's
//                                          // (the inbox in Home, which
//                                          // has no agents, or outside
//                                          // every project)
//   AgentWindows.open(projectId, agentId)  // a project's window on a session
//                                          // (agentId "" keeps the tab;
//                                          // "new" is the + new tab,
//                                          // "intake" the project's own)
//   AgentWindows.review(projectId, agentId) // the same, on the agent's
//                                          // changes (diff review)
//
// From outside the shell, `strata agent show <id>` (agent.window.open in
// strata-core, which announces the `agent.window.open` event this listens
// to), or `quickshell ipc call agents toggle` / `call agents show <id>` /
// `call agents review <id>`.
//
// Closing a window never stops an agent: it only unsubscribes from the
// conversation.
import Quickshell
import Quickshell.Io
import QtQuick
import ".."

Singleton {
    id: root

    // Project ids (numbers) with a window, in the order they were opened.
    property var projects: []
    // Project id (as a string) -> the agent id its window shows, "intake"
    // (the project tab) or "new". None for a window that is not open: it
    // opens on a session that needs you, else on the project tab.
    property var selected: ({})
    // Project id (as a string) -> the agent whose changes its window shows
    // instead of the conversation (diff review), or "".
    property var reviewing: ({})
    // Project id (as a string) -> true once its window has said the project
    // has no GitHub origin (the open issues): said once, then left out.
    property var issuesNoted: ({})
    // Project id (as a string) -> attachments (as agent.attachment.add
    // returns them) on their way to its window's reply box: a screenshot's
    // Send to agent (`attachments` on the agent.window.open event). The
    // window takes them (takeSent) as it opens, or at once if it is open.
    property var sent: ({})

    // Asks shell.qml to show the agent inbox: what the bind does where
    // there is no agent window to open.
    signal inboxWanted

    function project(id) {
        return StrataState.projects.find(p => p.id === id) ?? null;
    }

    // The window's title. Unique per project (workspaces are), so the
    // window can be found in Hyprland's list and its focus told apart, and
    // strata-core can move it to its project's workspace as it maps
    // (AGENT_WINDOW_TITLE_PREFIX in project/mod.rs).
    function title(id) {
        const p = project(id);
        return "Agents · " + (p ? p.workspace : id);
    }

    function isOpen(id) {
        return projects.indexOf(id) >= 0;
    }

    function isFocused(id) {
        const w = StrataState.hyprland?.activeWindow;
        return !!w && w.title === title(id);
    }

    function send(id, attachments) {
        const key = String(id);
        sent = Object.assign({}, sent, { [key]: (sent[key] ?? []).concat(attachments) });
    }

    // What was sent to project `id`'s window, now taken.
    function takeSent(id) {
        const key = String(id);
        const list = sent[key] ?? [];
        if (list.length > 0) {
            const rest = Object.assign({}, sent);
            delete rest[key];
            sent = rest;
        }
        return list;
    }

    function noteIssues(id) {
        issuesNoted = Object.assign({}, issuesNoted, { [String(id)]: true });
    }

    function select(id, agent) {
        selected = Object.assign({}, selected, { [String(id)]: agent });
    }

    // Shows agent `agent`'s changes in project `id`'s window (on), or its
    // conversation.
    function setReviewing(id, agent, on) {
        reviewing = Object.assign({}, reviewing, { [String(id)]: on ? agent : "" });
    }

    // Opens project `id`'s window on agent `agent`'s changes.
    function review(id, agent) {
        setReviewing(id, agent, true);
        open(id, agent);
    }

    // The bind: opens the focused project's window, focuses it if it is
    // open but not focused, and closes it if it has focus. In Home, which
    // has no agents, or outside every project, it shows the inbox instead:
    // never nothing.
    function toggle() {
        const id = StrataState.hyprland?.activeProject;
        if (typeof id !== "number" || project(id)?.home) {
            root.inboxWanted();
            return;
        }
        if (!isOpen(id))
            open(id, "");
        else if (isFocused(id))
            close(id);
        else
            focus(id);
    }

    // Shows project `id`'s window on `agent` (unchanged when ""): opens the
    // project first, so the window maps on its workspace. A project with no
    // terminals gets none when the window is about to map there: it is the
    // window the project was opened for. One already open (maybe moved
    // elsewhere) is only focused, so the project opens as it would anyway.
    function open(id, agent) {
        if (!project(id)) {
            console.warn("strata: no project", id, "for the agent window");
            return;
        }
        if (project(id).home) {
            root.inboxWanted();
            return;
        }
        if (agent)
            select(id, agent);
        StrataState.call("project.open", { project: id, terminal: isOpen(id) }, err => {
            if (err) {
                console.warn("strata: cannot open project", id, err.message);
                return;
            }
            if (isOpen(id))
                focus(id);
            else
                // Mapped now, on the focused workspace: the project's, or a
                // special workspace (comms, research) shown over it, from
                // which strata-core moves it to the project's, keeping its
                // focus. A new window takes focus from Hyprland on its own.
                projects = projects.concat([id]);
        });
    }

    function close(id) {
        projects = projects.filter(p => p !== id);
        const s = Object.assign({}, selected);
        delete s[String(id)];
        selected = s;
    }

    // Focuses an open window, through Hyprland's window list.
    function focus(id) {
        const wanted = title(id);
        StrataState.call("window.list", {}, (err, windows) => {
            const w = err ? null : windows.find(w => w.title === wanted);
            if (w)
                StrataState.call("window.focus", { address: w.address });
        });
    }

    // Focuses an agent's design window (the design viewer maps it titled
    // `strata-design:<agent id>`, docs/protocol.md "Design mode"), through
    // Hyprland's window list. `fail(message)` hears when it is not there.
    function focusDesign(agentId, fail) {
        const wanted = "strata-design:" + agentId;
        StrataState.call("window.list", {}, (err, windows) => {
            const w = err ? null : windows.find(w => w.title === wanted);
            if (w)
                StrataState.call("window.focus", { address: w.address }, focusErr => {
                    if (focusErr && fail)
                        fail(focusErr.message);
                });
            else if (fail)
                fail(err ? err.message : "The design window is not open yet.");
        });
    }

    // Opens an agent's session wherever it is known: the agents part says
    // which project's window holds it.
    function show(agentId) {
        const a = (StrataState.parts.agents ?? []).find(a => a.id === agentId);
        if (a && typeof a.projectId === "number")
            open(a.projectId, agentId);
    }

    // The same, on its changes.
    function showReview(agentId) {
        const a = (StrataState.parts.agents ?? []).find(a => a.id === agentId);
        if (a && typeof a.projectId === "number")
            review(a.projectId, agentId);
    }

    Connections {
        target: StrataState

        function onEvent(method, params) {
            if (method === "agent.window.open" && params) {
                // Before opening, so a window made for it finds them.
                if (Array.isArray(params.attachments) && params.attachments.length > 0)
                    root.send(params.project, params.attachments);
                root.open(params.project, params.agent ?? "");
            }
        }
    }

    IpcHandler {
        target: "agents"

        function toggle(): void {
            root.toggle();
        }

        function show(agent: string): void {
            root.show(agent);
        }

        function review(agent: string): void {
            root.showReview(agent);
        }
    }
}
