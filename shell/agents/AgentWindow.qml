// A project's agent window (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/agent-window.png): tabs for
// the project's hosted sessions (their dots turn while they work), the
// selected one's status strip (StatusStrip: state, tool, turn, sub-agents and
// background tasks), its conversation, and a reply box.
//
// The first tab is the project itself (#149, https://github.com/calebstewart/strata/tree/da4d7f5/docs/mockups/intake): its
// colour and name, where its intake conversation is (docs/agents.md,
// "Project intake"). Blank, it shows what the orchestrator was given
// (IntakeSnapshot: sessions in flight, parked ideas); once talked to, the
// conversation, and the proposal card (ProposalCard) when the orchestrator
// has proposed a session, or the GitHub write card (GithubWriteCard) when
// it proposed filing, editing or closing an issue: nothing is posted until
// the user approves it there (project.intake.github.approve), or the message
// card (MessageCard) when its SendMessage to a running session waits for the
// user's Send (project.intake.message.send). Under the snapshot, the repository's open GitHub
// issues (IssueList): a row's click fills the same card from the issue
// (project.issue.card), its Start starts it at once (project.issue.start).
// The receipt of an issue the orchestrator filed has the same Start, and
// opens the same card (#383).
// Start spawns it (project.intake.start) and
// switches to its tab; the project tab is blank again behind it. The tab
// has no ×: its menu has Close conversation and Park, and the conversation
// is never forgotten from here. The window opens on it unless a session
// needs you.
//
// A normal window (an xdg toplevel, not a layer surface), so Hyprland tiles
// it on the project's workspace like a terminal, and hides and shows it
// with the project. AgentWindows decides when it exists; closing it (the
// bind, or closing the window) never stops an agent.
//
// Each tab's conversation is kept once shown (up to `keptMax`, the most
// recently shown): it stays subscribed and built while another tab shows, so
// switching back is instant and keeps what was unfolded, where it was
// scrolled to and history past what a fresh subscribe sends. A tab's
// conversation goes, unsubscribing, when its agent leaves the window
// (closed, forgotten, or a Start or Close replacing the intake
// conversation). After a resync only the shown one asks for its history
// again at once; the others do when they are next shown.
//
// The keyboard: the reply box has it whenever the window has focus, as any
// text window would. Nothing here moves focus when a message arrives: only
// the user's own clicks and keys do (a tab, "Deny and say why…").
//
//   Enter          send the reply (a follow-up prompt, queued by the agent
//                  if it is mid-turn), answer its question, or start the
//                  new agent on the + new tab
//   Shift+Enter    a new line
//   /              at the start: the session's slash commands (Up/Down
//                  choose, Tab or Enter complete, Esc dismisses)
//   @              at the start or after a space: the worktree's files,
//                  matched fuzzily; Tab or Enter inserts the path
//   Esc            interrupt the turn (the button in the box too); between
//                  turns on the project tab, close the proposal card
//                  (an issue's, or the orchestrator's: project.intake.dismiss)
//                  from anywhere a field or popup does not take it first (in
//                  an edited card's field, the first Esc only leaves it)
//   Ctrl+Tab       next tab (Ctrl+Shift+Tab the previous one)
//   Ctrl+1…9       the first to ninth tab (Ctrl+1: the project)
//   Ctrl+N         the + new tab, which starts a session without intake
//   Up / Down      on the + new tab, with the box empty: choose a closed
//                  session (Enter reopens it, Delete discards it)
//   Ctrl+Enter     on the project tab, Start the proposed session
//                  (Ctrl+Shift+Enter: start it in the background, staying
//                  on the project tab)
//   Ctrl+.         stop the session (its tab stays; the next prompt resumes it)
//   Ctrl+W         close the session: stop it and remove its tab
//   F2             rename the session (in strata and in Claude Code)
//   Shift+Tab      the next permission mode: Default → Accept edits → Plan
//                  (never into Auto, Don't ask or Bypass)
//   Ctrl+Backspace in an empty box: clear the design's and the review's
//                  unsent notes
//
// The + new tab lists the project's closed sessions under the form
// (ClosedSessions, #234: agent.closed.list): Reopen puts one back as a tab
// (agent.reopen), whose next prompt resumes its conversation; Discard…
// confirms as Delete does.
//
// The status strip shows the session's model and permission mode as two
// controls; a click opens a menu of models (Claude Code's aliases, or
// "Other…" for a full id) or of modes. Bypass asks first (BypassConfirm).
// The + new tab has the same controls for the agent it starts; its model
// and mode start as the project's defaults (project.defaultModel,
// project.defaultMode), which the link beside them shows and changes: a
// menu of the two, each opening its own (any model; any mode but Bypass).
//
// Each tab has a menu (SessionMenu: ⋯ on the selected tab, or a right-click)
// with those and Delete…, which confirms first (DeleteConfirm). × on the other
// tabs closes them.
//
// Conversation | Changes in the header switches a session with a worktree to
// its diff review (DiffReview, https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/diff-review.png), which
// takes the keyboard until Esc brings the conversation back. The inbox's
// `d` opens the window there (AgentWindows.review).
//
// Review notes (#239): notes pinned to lines in Changes (review.note.*)
// show above the reply box with the design's, and go with the next prompt
// the same way (strata-core adds them: docs/protocol.md, "Review notes");
// Changes' Send now sends them alone and shows the conversation.
//
// Design mode (#130): while the session has a design open, the strip says
// so ("◧ design open"; a click focuses the design window), and its unsent
// notes show above the reply box, which joins them. Enter sends them with
// the reply, or alone from an empty box (strata-core adds them to the
// prompt: docs/protocol.md, "Design mode"); × removes one, Ctrl+Backspace in
// an empty box clears them. The tab menu's "Open design…" lists the
// session's own designs (`agent.design.list`), newest opened first, to show
// one again, and takes the path of another file from the worktree.
//
// Approving a design: design mode runs in plan mode, and the agent asks
// for approval by leaving it (ExitPlanMode, #378). Its request card shows
// the design it is for, and the reply box answers it: Enter keeps
// designing (the text and the design's unsent notes go with the denial),
// Ctrl+Enter approves (agent.request.answer `approvePlan`) with the text,
// the notes the user sees, and the follow-ups the card's chips ask for
// ("open a PR", "code review", starting from the project's settings:
// agent.design.approval). The agent closes the design itself.
//
// Attachments (#235): Ctrl+V with an image on the clipboard (and no text)
// attaches it; files dropped on the window are attached too. Each shows as
// a chip above the reply box (× removes it) and goes with the next prompt
// or start, as strata-core staged it (agent.attachment.*: an image as
// itself, a small text file as its contents, any other file as its path).
// Each tab keeps its own. An answer to a question takes text only: the
// chips wait for the next prompt. An image over the cap (#267) waits on
// its chip for the user to scale it down or send it as a path
// (agent.attachment.fit; Ctrl+Shift+S scales them all), and nothing is
// sent until they do.
import Quickshell
import QtQuick
import ".."
import "unsent.js" as Unsent

FloatingWindow {
    id: win

    // The project's id (AgentWindows.projects).
    required property var modelData
    readonly property int projectId: modelData
    readonly property var project: AgentWindows.project(projectId)

    // The project's sessions: its hosted agents, and those handed off to a
    // terminal (shown as such, read-only), oldest first. Its intake
    // conversation is the project tab, not one of these.
    readonly property var sessions: (StrataState.parts.agents ?? []).filter(a => a.projectId === projectId && a.intake !== true && (a.hosted || typeof a.handedOffAt === "number"))

    // ---- The project tab: the intake conversation ----

    // The project's entry in the `intake` part.
    readonly property var intakePart: (StrataState.parts.intake ?? []).find(i => i.project === projectId) ?? null
    // The conversation a Start or Close returned, until the part catches
    // up (it still names `intakeRetired`, the one that ended).
    property var intakeOverride: null
    property string intakeRetired: ""
    readonly property var intake: intakeOverride && (!intakePart || intakePart.agent === intakeRetired) ? intakeOverride : intakePart
    readonly property var intakeAgent: intake ? (StrataState.parts.agents ?? []).find(a => a.id === intake.agent) ?? null : null
    // It has had a prompt: the conversation shows, not the snapshot.
    readonly property bool intakeStarted: !!intake && typeof intake.startedAt === "number"
    readonly property var proposal: intake ? intake.proposal ?? null : null
    // The GitHub write the orchestrator proposed, waiting for Approve or
    // Decline (GithubWriteCard), and how the last one ended, until the next
    // prompt. A write closes the proposal (strata-core clears it).
    readonly property var githubWrite: intake ? intake.githubWrite ?? null : null
    readonly property var githubReceipt: intake ? intake.githubReceipt ?? null : null
    property bool githubApproving: false
    // The message to a running session the orchestrator wants to send,
    // waiting for Send or Decline (MessageCard, #375), and how the last
    // one ended, until the next prompt. It too closes the proposal.
    readonly property var intakeMessage: intake ? intake.message ?? null : null
    readonly property var intakeMessageReceipt: intake ? intake.messageReceipt ?? null : null
    property bool messageSending: false
    // Parked ideas (#147): the part's own, else the snapshot's.
    readonly property var ideas: intake ? (intake.ideas ?? (intake.snapshot ? intake.snapshot.ideas ?? [] : [])) : []
    // A conversation could not be opened (a project outside a repository).
    property string intakeError: ""
    property bool intakeOpening: false
    // A Start of the orchestrator's proposal is under way; the issues
    // whose Start is (by number: true), each on its own, so a second issue
    // can be started in the background while the first still spawns.
    property bool starting: false
    property var startingIssues: ({})
    // A session tab's own proposal card (docs/agents.md, "Session
    // proposals"): the selected regular session's `proposal`; the agent
    // whose card is being started ("" for none), and the card last closed,
    // so a second Esc before the part catches up is not an error.
    readonly property var sessionProposal: !intakeShown && selectedId !== "new" && !!agent && agent.hosted && !agent.intake && !reviewing ? agent.proposal ?? null : null
    property string sessionStarting: ""
    property real sessionDismissedAt: 0
    // Counts the Starts begun: a Start that ends after another began shows
    // its session as a background one does, so it does not pull the user
    // off the list they are starting from.
    property int startsBegun: 0

    // ---- The project tab: open issues (docs/protocol.md, "Open issues") ----

    // `project.issues`' last answer, or why there is none ({reason,
    // message, until?}), and whether a fetch is on its way.
    property var issueList: null
    property var issueError: null
    property bool issuesLoading: false
    // The error says there is no GitHub origin, and was said before.
    property bool issueErrorHidden: false
    property int issueRequest: 0
    property string issueSort: "updated"
    property string issueLabel: ""
    // The order and label the shown list was read with: a fetch for
    // another that fails goes back to these, keeping the list (and its
    // "all" chip) in view.
    property string issueListSort: "updated"
    property string issueListLabel: ""
    // The label chips, from the last list fetched without a label.
    property var issueChips: []
    property int issueChipTotal: 0
    // When the list was last asked for: its ages count from then.
    property real issueNow: Date.now()
    // The issue whose card is being fetched (0: none), and the card
    // itself: project.issue.card's answer, with `proposedAt` (a counter, so
    // ProposalCard loads each new card) and `model`.
    property int issueLoading: 0
    property var issueCard: null
    property int issueCards: 0
    readonly property bool snapshotShown: intakeShown && !intakeStarted
    readonly property bool issuesShown: issueList !== null || issuesLoading || (issueError !== null && !issueErrorHidden)
    // The card on the project tab: the orchestrator's proposal, else an
    // issue's while the tab is blank, or one opened from a filed issue's
    // receipt (`fromReceipt`).
    readonly property var cardProposal: githubWrite || intakeMessage ? null : proposal ?? (intakeStarted && !(issueCard && issueCard.fromReceipt) ? null : issueCard)
    onSnapshotShownChanged: {
        if (snapshotShown)
            fetchIssues(false);
    }
    // A conversation took over the tab: the issue's card is done with.
    onIntakeStartedChanged: {
        if (intakeStarted)
            issueCard = null;
    }
    // A card opened from a receipt goes with it: when another write is
    // proposed, or the receipt is another's or gone (the next prompt).
    onGithubWriteChanged: {
        if (githubWrite && issueCard && issueCard.fromReceipt)
            issueCard = null;
    }
    onGithubReceiptChanged: {
        if (issueCard && issueCard.fromReceipt && (!githubReceipt || githubReceipt.number !== issueCard.issue))
            issueCard = null;
    }
    // The sessions started from an issue here (by number: {agent, seen}).
    // One counts from its Start's answer, before the agents part has it,
    // until it has been seen there and gone.
    property var issueSessions: ({})
    function markIssueSessionsSeen() {
        let changed = false;
        const out = Object.assign({}, issueSessions);
        for (const n in out)
            if (!out[n].seen && sessions.some(a => a.id === out[n].agent)) {
                out[n] = {
                    agent: out[n].agent,
                    seen: true
                };
                changed = true;
            }
        if (changed)
            issueSessions = out;
    }
    // The receipt's filed issue: the session open for it, if any.
    readonly property int receiptIssue: githubReceipt && githubReceipt.created === true ? githubReceipt.number ?? 0 : 0
    readonly property string receiptSession: receiptIssue > 0 ? sessionForIssue(receiptIssue) : ""

    // Sessions (by agent id) started from intake, whose first prompt is
    // their brief (agent.brief's `intake`): true, false, or not asked yet.
    property var fromIntake: ({})

    // The project tab's dot after its name, while another tab is shown:
    // mauve when the orchestrator waits on you, the accent while a
    // proposal waits or a conversation is under way.
    readonly property color intakeBadge: {
        if (intakeMessage || (intakeAgent && (intakeAgent.state === "needs_permission" || intakeAgent.state === "waiting_input" || (intakeAgent.live?.held?.length ?? 0) > 0)))
            return Theme.attention;
        if (proposal || githubWrite || intakeStarted)
            return Theme.accent;
        return "transparent";
    }

    // The selected tab: an agent's id, "intake" (the project tab) or "new".
    // A selection whose agent has not reached the agents part yet (just
    // spawned) or has left it falls back to the project tab, as does the
    // intake agent's own id (the inbox, a toast or the palette opening it).
    readonly property string selectedId: {
        const s = AgentWindows.selected[String(projectId)];
        if (s === "new")
            return "new";
        if (s && s !== "intake" && sessions.some(a => a.id === s))
            return s;
        return "intake";
    }
    readonly property bool intakeShown: selectedId === "intake"
    readonly property var agent: agentFor(selectedId)
    readonly property bool handedOff: !!agent && !agent.hosted
    // What the session is called: its title, else its worktree's name.
    readonly property string agentTitle: agent ? (agent.title || agent.name) : ""
    // The selected session's changes show instead of its conversation.
    readonly property bool reviewing: !!agent && !!agent.worktree && AgentWindows.reviewing[String(projectId)] === agent.id

    // What the selected agent waits on, by request id (as a string).
    readonly property var pending: {
        const out = {};
        for (const r of StrataState.parts.agentRequests ?? [])
            if (agent && r.agent === agent.id)
                out[String(r.id)] = r;
        return out;
    }
    // What each agent waits on, by agent id then request id: the kept
    // conversations' requests.
    readonly property var pendingFor: {
        const out = {};
        for (const r of StrataState.parts.agentRequests ?? []) {
            out[r.agent] = out[r.agent] ?? {};
            out[r.agent][String(r.id)] = r;
        }
        return out;
    }
    // A question the reply box can answer: one that asks one thing.
    readonly property var question: {
        for (const id in pending) {
            const r = pending[id];
            if (r.kind === "question" && (r.questions ?? []).length === 1)
                return r;
        }
        return null;
    }
    // A plan waiting for approval (an ExitPlanMode request, #378). The
    // reply box answers it: Enter keeps planning (the text and the design's
    // notes go to the agent with the denial), Ctrl+Enter approves with
    // them.
    readonly property var plan: {
        for (const id in pending) {
            if (pending[id].kind === "plan")
                return pending[id];
        }
        return null;
    }
    // The plan is the session's shown design, and the design's unsent
    // notes, which go with either answer.
    readonly property bool planShown: !!plan && !!design && !!plan.target && design.path === plan.target
    readonly property int planNotes: plan && design ? notes.length : 0
    // The follow-ups Approve asks for (agent.design.approval), fetched for
    // each plan; the chips are this window's from those defaults.
    property var planApproval: null
    property var planApprovalFor: -1
    property bool planPullRequest: false
    property bool planCodeReview: false
    readonly property var planFollowUps: plan && planApproval !== null && planApprovalFor === plan.id ? {
        pullRequest: planPullRequest,
        codeReview: planCodeReview,
        custom: planApproval.custom === true
    } : null
    onPlanChanged: Qt.callLater(loadApproval)
    readonly property bool busy: !!agent && ["running", "needs_permission", "waiting_input"].indexOf(agent.state) >= 0
    // Replies sent that have not reached the conversation yet: the agent's
    // queued prompts (`live.queued`) sent mid-turn and not taken yet (one
    // sent to an idle agent is taken at once, and would only flash), less
    // the ones its conversation (the kept one shown, once it is) has.
    readonly property var queued: !agent || handedOff || !agent.live ? [] : (agent.live.queued ?? []).filter(q => q.midTurn === true && !q.taken && !(conversation && conversation.agentId === agent.id && conversation.rev >= 0 && conversation.delivered[q.uuid]))
    // Replies the selected session ended without taking (`live.unsent`):
    // they go back into its reply box (restoreUnsent). Another tab's wait
    // in strata-core until that tab is shown.
    readonly property int unsentCount: agent && !handedOff && agent.live ? (agent.live.unsent ?? []).length : 0
    // A reply being edited that left the queue some other way (sent again
    // under a new uuid, withdrawn elsewhere): its editor goes. One the
    // session ended with comes back in the box first (restoreUnsent).
    // Read from the agent itself: the properties made from it may not have
    // caught up yet.
    onQueuedChanged: {
        const a = agent;
        const open = a ? queuedEdits[a.id] ?? null : null;
        if (!open || !a.live || restoring !== "" || queuedBusy !== "")
            return;
        const there = list => (list ?? []).some(q => q.uuid === open.uuid);
        if (!there(a.live.queued) && !there(a.live.unsent))
            setQueuedEdit(a.id, null);
    }
    // The agent whose unsent replies are being taken back, or "".
    property string restoring: ""
    // The queued reply being edited in each session (#388): agent id →
    // {uuid, text}, its draft. It stays (and the replies stay held) across
    // a change of tab, until it is saved or kept.
    property var queuedEdits: ({})
    readonly property var queuedEdit: agent && !handedOff ? queuedEdits[agent.id] ?? null : null
    // A hold, save or keep is on its way, for this agent id.
    property string queuedBusy: ""
    onUnsentCountChanged: Qt.callLater(restoreUnsent)
    // An intake conversation's next one can have as many.
    readonly property string unsentFrom: agent ? agent.id : ""
    onUnsentFromChanged: Qt.callLater(restoreUnsent)
    // The session's open design (the `designs` part), and its unsent notes.
    readonly property var design: agent && agent.hosted ? (StrataState.parts.designs ?? {})[agent.id] ?? null : null
    readonly property var notes: design ? design.notes ?? [] : []
    // The session's unsent review notes (the `reviewNotes` part).
    readonly property var reviewNotes: agent && agent.hosted ? (StrataState.parts.reviewNotes ?? {})[agent.id] ?? [] : []
    readonly property int noteCount: notes.length + reviewNotes.length
    // The session the user has in focus: this window is Hyprland's active
    // one and shows it. strata-core is told (agent.window.focus), since an
    // agent shows a design without asking only while the user is with it
    // (docs/agents.md, "Design mode").
    readonly property string focusedAgent: AgentWindows.isFocused(projectId) && agent && agent.hosted ? agent.id : ""
    // What strata-core was last told this window has in focus, or "".
    property string reportedFocus: ""
    onFocusedAgentChanged: reportFocus(false)

    // Tells strata-core about a change of focus; `again` repeats it (it
    // restarted, and lost it).
    function reportFocus(again) {
        const was = reportedFocus;
        const now = focusedAgent;
        if (was === now && !again)
            return;
        // An unfocus clears only the agent it names, so the order of two
        // windows' reports does not matter.
        if (was !== "" && was !== now)
            StrataState.call("agent.window.focus", { agent: was, focused: false });
        if (now !== "")
            StrataState.call("agent.window.focus", { agent: now, focused: true });
        reportedFocus = now;
    }
    // Enter sends the notes from an empty box: a prompt, not an answer.
    readonly property bool notesAlone: (plan ? planNotes > 0 : noteCount > 0) && !question && selectedId !== "new"
    // Attachments go without text (not with an answer, which is text).
    readonly property bool attachedAlone: attached.length > 0 && !question
    // Every tab, in order.
    readonly property var tabIds: ["intake"].concat(sessions.map(a => a.id), ["new"])
    // The session tabs, by agent id: the tabs (and their turning dots) stay
    // while the agents part changes, and each looks its agent up.
    KeyedModel {
        id: sessionTabs

        keys: win.sessions.map(a => a.id)
    }

    // The conversations kept (`kept`: {agentId}, in the order made), the
    // most recently shown last in `recent`, and the one shown.
    readonly property int keptMax: 8
    property var recent: []
    property Conversation conversation: null

    ListModel {
        id: kept
    }

    // Keeps the shown agent's conversation, and lets go of the ones whose
    // agent left the window and the least recently shown past `keptMax`.
    function keepConversations() {
        const live = sessions.map(a => a.id);
        if (intakeAgent)
            live.push(intakeAgent.id);
        let order = recent.filter(id => live.indexOf(id) >= 0);
        if (agent)
            order = order.filter(id => id !== agent.id).concat([agent.id]);
        order = order.slice(Math.max(0, order.length - keptMax));
        recent = order;
        for (let i = kept.count - 1; i >= 0; i--)
            if (order.indexOf(kept.get(i).agentId) < 0)
                kept.remove(i);
        if (agent && !Array.from({ length: kept.count }, (_, i) => kept.get(i).agentId).includes(agent.id))
            kept.append({ agentId: agent.id });
    }
    onAgentChanged: keepConversations()
    onSessionsChanged: {
        keepConversations();
        markIssueSessionsSeen();
    }
    onIntakeAgentChanged: keepConversations()

    // Half-typed replies, per tab, so switching tabs never sends one to
    // the wrong agent.
    property var drafts: ({})
    property string draftFor: ""
    // Attachments for the next prompt (as agent.attachment.add returns
    // them): the shown tab's, and the other tabs' by tab.
    property var attached: []
    property var attachedDrafts: ({})
    property string status: ""
    property bool sending: false
    // Per agent id, the turn (its `since`) a prompt was sent after. That
    // turn's suggestion stays hidden: the box empties on send before the
    // agent's next state arrives, and the old suggestion must not show
    // again meanwhile. The next turn has a new `since`.
    property var spentTurns: ({})
    // Said in the status line, not as an error, until the tab changes: a
    // session started in the background.
    property string notice: ""
    // The selected tab's slash commands (agent.commands), and the session
    // they come from when it is another one ("" for its own).
    property var commands: []
    property string commandsFrom: ""
    // The selected tab's worktree files (agent.files), for @mentions.
    property var files: []
    property bool filesTruncated: false
    // The project's closed sessions (agent.closed.list), for session
    // references: asked when a tab shows, when sessions open or close, and
    // with the files.
    property var mentionClosed: []
    // The sessions a reference can name, for the reply box: this
    // project's open sessions with a branch, the selected one left out,
    // most recently active first; then those closed, most recently closed
    // first, unless an open one has the branch again.
    readonly property var mentionSessions: {
        const open = sessions.filter(a => a.id !== selectedId && typeof a.branch === "string" && a.branch !== "").slice().sort((a, b) => (b.since ?? 0) - (a.since ?? 0)).map(a => ({
                    agent: a.id,
                    title: a.title || a.name || a.branch,
                    branch: a.branch,
                    state: a.state,
                    review: a.awaitingReview === true,
                    since: a.since ?? 0
                }));
        const taken = new Set(open.map(o => o.branch));
        const closed = mentionClosed.filter(c => c.agent !== selectedId && typeof c.branch === "string" && c.branch !== "" && !taken.has(c.branch)).map(c => ({
                    agent: c.agent,
                    title: c.title || c.branch,
                    branch: c.branch,
                    state: "ended",
                    review: false,
                    since: c.closedAt ?? 0,
                    // Listed in the popup only if closed in the last 30
                    // days; older ones are still references.
                    recent: typeof c.closedAt === "number" && c.closedAt >= Date.now() - 30 * 24 * 3600 * 1000
                }));
        return open.concat(closed);
    }
    // The session whose title is being edited in the header, or "".
    property string renaming: ""
    // The model and mode the + new tab's agent starts with, as picked there
    // ("": not picked; each then is the project's default, else Claude
    // Code's settings decide). "default" as the model is Claude Code's
    // default picked over the project's.
    property string newModel: ""
    property string newMode: ""
    // The project's default mode for new sessions (project.defaultMode, #175;
    // "": none). Never bypass.
    readonly property string projectMode: project ? (project.defaultPermissionMode ?? "") : ""
    // The project's default model for new sessions (project.defaultModel,
    // #257; "": none).
    readonly property string projectModel: project ? (project.defaultModel ?? "") : ""
    // The tab the model or mode menu (or the Bypass confirm) is for.
    property string pickFor: ""
    // The session the design path is asked for.
    property string designFor: ""
    // A menu, confirm or rename has the keyboard: the session keys wait.
    readonly property bool modal: menu.open || hostPop.open || deleteConfirm.open || renaming !== "" || modelMenu.open || modeMenu.open || defaultsMenu.open || bypassConfirm.open || designMenu.open || issueMenu.open

    onSelectedIdChanged: {
        if (draftFor !== "") {
            drafts[draftFor] = reply.text;
            attachedDrafts[draftFor] = attached;
        }
        reply.text = drafts[selectedId] ?? "";
        attached = attachedDrafts[selectedId] ?? [];
        draftFor = selectedId;
        status = "";
        notice = "";
        Qt.callLater(restoreUnsent);
        commands = [];
        commandsFrom = "";
        files = [];
        filesTruncated = false;
        renaming = "";
        askBrief();
        // A prompt put back in the box can name a closed session before
        // any @ is typed.
        loadMentionClosed();
        // The + new tab's closed sessions, asked afresh each time it shows.
        closedChosenId = "";
        if (selectedId === "new")
            loadClosed();
    }
    Component.onCompleted: {
        // A window opened without a tab to show: a session that needs you,
        // else the project tab. Decided once, so nothing that happens
        // later moves the tab.
        if (AgentWindows.selected[String(projectId)] === undefined) {
            const waiting = sessions.find(a => a.hosted && (a.state === "needs_permission" || a.state === "waiting_input" || (a.live?.held?.length ?? 0) > 0));
            AgentWindows.select(projectId, waiting ? waiting.id : "intake");
        }
        draftFor = selectedId;
        askBrief();
        keepConversations();
        Qt.callLater(restoreUnsent);
        if (!intakePart || !intakePart.snapshot)
            openIntake();
        if (snapshotShown)
            fetchIssues(false);
        takeSent();
        if (reviewing)
            review.forceActiveFocus();
        reportFocus(false);
    }
    Component.onDestruction: {
        if (reportedFocus !== "")
            StrataState.call("agent.window.focus", { agent: reportedFocus, focused: false });
    }

    // Attachments sent to this window from outside (a screenshot's Send to
    // agent, AgentWindows.sent): into the shown tab's box when it takes a
    // prompt, else the + new tab's. Out of review, so the box shows.
    function takeSent() {
        const list = AgentWindows.takeSent(projectId);
        if (list.length === 0)
            return;
        if (selectedId !== "new" && (!agent || handedOff))
            AgentWindows.select(projectId, "new");
        if (reviewing)
            AgentWindows.setReviewing(projectId, agent.id, false);
        for (const a of list)
            addAttached(selectedId, a);
        status = "";
    }

    Connections {
        target: AgentWindows

        function onSentChanged() {
            win.takeSent();
        }
    }

    // The part lost the project's conversation (it was forgotten), or the
    // conversation a Start or Close returned has reached it.
    onIntakePartChanged: {
        if (intakeOverride && intakePart && intakePart.agent !== intakeRetired) {
            intakeOverride = null;
            intakeRetired = "";
        }
        if (!intakePart && !intakeOverride)
            openIntake();
    }

    Connections {
        target: StrataState

        // Reconnected: the part comes again, and may still lack it.
        function onResynced() {
            if (!win.intakePart || !win.intakePart.snapshot)
                win.openIntake();
            win.reportFocus(true);
        }
    }

    // Only the user's own keys and clicks change this, so the keyboard
    // follows it.
    onReviewingChanged: reviewing ? review.forceActiveFocus() : reply.forceActiveFocus()

    function showChanges(on) {
        if (agent)
            AgentWindows.setReviewing(projectId, agent.id, on);
    }

    title: AgentWindows.title(projectId)
    color: Theme.background
    // Only a floating window uses these; tiled, Hyprland sizes it.
    implicitWidth: Theme.paletteWidth
    implicitHeight: Theme.paletteWidth * 0.75

    // The compositor closed it (the close-window bind): forget it, so the
    // bind opens a fresh one.
    onClosed: AgentWindows.close(projectId)

    function stateColor(a) {
        if (!a.hosted)
            return Theme.muted;
        // A message from another session waits for you to deliver it.
        if ((a.live?.held?.length ?? 0) > 0)
            return Theme.attention;
        switch (a.state) {
        case "needs_permission":
        case "waiting_input":
            return Theme.attention;
        case "running":
            return Theme.accent;
        case "done":
            return Theme.ok;
        case "failed":
            return Theme.error;
        default:
            return Theme.text3;
        }
    }

    // The tail of a path: `strata-wt/flaky-test`.
    function shortPath(path) {
        const parts = (path ?? "").split("/").filter(s => s);
        return parts.slice(-2).join("/");
    }

    function selectTab(id) {
        AgentWindows.select(projectId, id);
        // The user picked it: the reply box (or its review) is where they
        // type next.
        (reviewing ? review : reply).forceActiveFocus();
    }

    function cycle(delta) {
        const ids = tabIds;
        const at = Math.max(0, ids.indexOf(selectedId));
        selectTab(ids[(at + delta + ids.length) % ids.length]);
    }

    // Ctrl+1…9: the tab at `index` (0: the project's), if there is one.
    function selectNth(index) {
        if (index < tabIds.length)
            selectTab(tabIds[index]);
    }

    // The agent a tab shows: the intake conversation's on the project tab.
    function agentFor(tab) {
        if (tab === "intake")
            return intakeAgent;
        return sessions.find(a => a.id === tab) ?? null;
    }

    // ---- Project intake (docs/protocol.md, "Project intake") ----

    // Opens the project's conversation, or fetches the one it has (with a
    // fresh snapshot after a restart of strata-core).
    function openIntake() {
        if (intakeOpening || !project)
            return;
        intakeOpening = true;
        StrataState.call("project.intake.open", { project: projectId }, err => {
            intakeOpening = false;
            intakeError = err ? err.message : "";
        });
    }

    // A Start or Close ended conversation `retired` and returned `info`,
    // the blank one after it: show it now, not when the part says so. A
    // part that already moved past `retired` is newer than `info`.
    function adoptIntake(retired, info) {
        if (!info || (intakePart && intakePart.agent !== retired))
            return;
        intakeRetired = retired;
        intakeOverride = info;
    }

    function closeIntake() {
        if (!intake)
            return;
        const old = intake.agent;
        StrataState.call("project.intake.close", { project: projectId }, (err, result) => {
            if (err)
                report(err);
            else
                adoptIntake(old, result);
        });
    }

    // Parked ideas are #147's: a strata-core without them says so.
    function ideaError(err) {
        if (!err)
            return;
        status = err.code === -32601 ? "Parked ideas need a newer strata-core." : err.message;
    }

    function park() {
        if (!intake)
            return;
        const old = intake.agent;
        StrataState.call("project.idea.park", { project: projectId }, (err, result) => {
            ideaError(err);
            if (!err && result && result.intake)
                adoptIntake(old, result.intake);
        });
    }

    function resumeIdea(id) {
        StrataState.call("project.idea.resume", { id: id }, err => {
            ideaError(err);
            if (!err)
                selectTab("intake");
        });
    }

    // Esc on the orchestrator's proposal: closed, the conversation goes on
    // (strata-core tells the orchestrator with the next prompt). Named by
    // when it was proposed, so a newer one that crossed it stays.
    property real dismissedAt: 0
    function dismissProposal() {
        // Once per card: a second Esc before the part catches up is not an
        // error.
        if (!proposal || !intake || proposal.proposedAt === dismissedAt)
            return;
        dismissedAt = proposal.proposedAt;
        StrataState.call("project.intake.dismiss", {
            project: projectId,
            proposedAt: proposal.proposedAt
        }, err => {
            if (!err)
                return;
            dismissedAt = 0;
            status = err.code === -32601 ? "Closing a proposal needs a newer strata-core." : err.message;
        });
    }

    // Esc that nothing else took, while the project tab shows a card: as
    // ProposalCard.esc. False if it did nothing.
    function escapeCard() {
        if (sessionCard.visible)
            return sessionCard.esc();
        return intakeShown && !!cardProposal && card.esc();
    }

    // Start on a session tab's card, with the card as edited: the session
    // starts from the project's main checkout, as the intake card's does,
    // and the proposing session goes on. Shows it unless `background`.
    function startSessionProposal(title, branch, brief, model, background, mode) {
        if (sessionStarting !== "" || !agent)
            return;
        const from = agent.id;
        sessionStarting = from;
        sessionCard.error = "";
        const begun = beginStart();
        const params = {
            agent: from,
            title: title,
            branch: branch,
            brief: brief
        };
        if (model !== "")
            params.model = model;
        if (mode === "plan")
            params.mode = mode;
        StrataState.call("agent.proposal.start", params, (err, result) => {
            sessionStarting = "";
            if (err) {
                // The card stays, to fix and try again.
                if (agent && agent.id === from)
                    sessionCard.error = err.code === -32601 ? "Starting a session's proposal needs a newer strata-core." : err.message;
                else
                    status = err.message;
                return;
            }
            started(result.agent, title, background || !agent || agent.id !== from, begun);
        });
    }

    // Close on (or Esc from) a session tab's card.
    function dismissSessionProposal() {
        const p = sessionProposal;
        if (!p || p.proposedAt === sessionDismissedAt)
            return;
        sessionDismissedAt = p.proposedAt;
        StrataState.call("agent.proposal.dismiss", {
            agent: agent.id,
            proposedAt: p.proposedAt
        }, err => {
            if (!err)
                return;
            sessionDismissedAt = 0;
            status = err.message;
        });
    }

    function dropIdea(id) {
        StrataState.call("project.idea.drop", { id: id }, err => ideaError(err));
    }

    // A Start begins: the status line's last error and notice are about
    // an earlier one. Returns its number, for `started`.
    function beginStart() {
        status = "";
        notice = "";
        return ++startsBegun;
    }

    // Start `begun` made session `agent`: shown, unless `background` or
    // another Start began since; then the status line says so, and its tab
    // is in the strip.
    function started(agent, title, background, begun) {
        if (background || begun !== startsBegun)
            notice = "Started “" + title + "” in the background.";
        else
            selectTab(agent);
    }

    // Start on the proposal card, with the card as edited; shows the new
    // session unless `background`.
    function startProposal(title, branch, brief, model, background, mode) {
        if (starting || !intake)
            return;
        starting = true;
        card.error = "";
        const begun = beginStart();
        const old = intake.agent;
        const params = {
            project: projectId,
            title: title,
            branch: branch,
            brief: brief
        };
        // "default" is Claude Code's, picked over the project's default.
        if (model !== "")
            params.model = model;
        // Plan, to design first; else the project's default.
        if (mode === "plan")
            params.mode = mode;
        StrataState.call("project.intake.start", params, (err, result) => {
            starting = false;
            if (err) {
                // The card and the conversation stay, to fix and try again.
                card.error = err.message;
                return;
            }
            fromIntake = Object.assign({}, fromIntake, { [result.agent]: true });
            adoptIntake(old, result.intake);
            started(result.agent, title, background, begun);
        });
    }

    // Approve on the GitHub write card, with the card as edited: strata-core
    // writes, and the receipt comes back in the part. A failure stays on
    // the card.
    function approveGithubWrite(fields) {
        if (githubApproving || !githubWrite)
            return;
        githubApproving = true;
        writeCard.error = "";
        const params = Object.assign({
            project: projectId,
            id: githubWrite.id
        }, fields);
        StrataState.call("project.intake.github.approve", params, err => {
            githubApproving = false;
            if (err)
                writeCard.refuse(params.id, fields, err);
        });
    }

    function declineGithubWrite() {
        if (githubApproving || !githubWrite)
            return;
        writeCard.error = "";
        StrataState.call("project.intake.github.decline", {
            project: projectId,
            id: githubWrite.id
        }, err => {
            if (err)
                writeCard.error = err.message;
        });
        reply.forceActiveFocus();
    }

    // Send on the message card, to the session and with the text as the
    // user left them: strata-core answers the orchestrator's waiting
    // SendMessage, and the receipt comes back in the part. A failure stays
    // on the card.
    function sendIntakeMessage(agent, text) {
        if (messageSending || !intakeMessage)
            return;
        messageSending = true;
        messageCard.error = "";
        const id = intakeMessage.id;
        StrataState.call("project.intake.message.send", {
            project: projectId,
            id: id,
            to: agent,
            text: text
        }, err => {
            messageSending = false;
            if (err)
                messageCard.refuse(id, text, err);
            else
                reply.forceActiveFocus();
        });
    }

    function declineIntakeMessage() {
        if (messageSending || !intakeMessage)
            return;
        messageCard.error = "";
        StrataState.call("project.intake.message.decline", {
            project: projectId,
            id: intakeMessage.id
        }, err => {
            if (err)
                messageCard.error = err.message;
        });
        reply.forceActiveFocus();
    }

    // Opens a GitHub page the write card names (strata-core builds them).
    function openGithubUrl(url) {
        if ((url ?? "").startsWith("https://github.com/"))
            Qt.openUrlExternally(url);
    }

    // The card docked above the reply box, if one shows: the proposal's,
    // else the GitHub write's, else the message's.
    readonly property Item dock: card.visible ? card : sessionCard.visible ? sessionCard : writeCard.visible ? writeCard : messageCard.visible ? messageCard : null

    // ---- Open issues ----

    // The labels of `issues`, most used first: [{name, color, count}].
    function labelsOf(issues) {
        const by = {};
        for (const i of issues)
            for (const l of i.labels ?? []) {
                by[l.name] = by[l.name] ?? {
                    name: l.name,
                    color: l.color,
                    count: 0
                };
                by[l.name].count += 1;
            }
        return Object.values(by).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
    }

    // Asks for the open issues in the chosen order and label: strata-core
    // answers from its cache while that is fresh, unless `refresh`.
    function fetchIssues(refresh) {
        if (!project)
            return;
        const request = ++issueRequest;
        issuesLoading = true;
        issueNow = Date.now();
        const params = {
            project: projectId,
            sort: issueSort
        };
        if (issueLabel !== "")
            params.label = issueLabel;
        if (refresh)
            params.refresh = true;
        StrataState.call("project.issues", params, (err, result) => {
            if (request !== issueRequest)
                return;
            issuesLoading = false;
            issueNow = Date.now();
            if (err) {
                const reason = err.code === -32601 ? "old_core" : (err.data && err.data.reason) || "other";
                // Another order or label failed: the list shown stays, as
                // it was read, and the status line says why.
                if (issueList && (issueSort !== issueListSort || issueLabel !== issueListLabel)) {
                    status = issueFailure(err, reason);
                    issueSort = issueListSort;
                    issueLabel = issueListLabel;
                    return;
                }
                issueList = null;
                issueError = {
                    reason: reason,
                    message: err.message,
                    until: err.data ? err.data.until : undefined
                };
                // No GitHub origin: said once in the project, then left out.
                const noGithub = reason === "no_origin" || reason === "not_github" || reason === "old_core";
                issueErrorHidden = noGithub && AgentWindows.issuesNoted[String(projectId)] === true;
                if (noGithub)
                    AgentWindows.noteIssues(projectId);
                return;
            }
            issueError = null;
            issueErrorHidden = false;
            issueList = result;
            issueListSort = params.sort;
            issueListLabel = params.label ?? "";
            if (issueLabel === "") {
                issueChips = labelsOf(result.issues ?? []);
                issueChipTotal = (result.issues ?? []).length;
            }
        });
    }

    // Why another order or label could not be read, in a line.
    function issueFailure(err, reason) {
        if (err.code === -32602)
            return "GitHub can't list issues by that label.";
        return ({
                rate_limited: "GitHub's rate limit is used up; showing the list from before.",
                unreachable: "Can't reach GitHub; showing the list from before.",
                no_token: "strata has no GitHub token; sign in with gh auth login.",
                refused: "GitHub refused strata's token; sign in again with gh auth login."
            })[reason] ?? err.message;
    }

    function openIssueSortMenu(chip) {
        const issues = issueList ? issueList.issues ?? [] : [];
        const priority = issues.some(i => (i.labels ?? []).some(l => /^priority\s*:/i.test(l.name)));
        issueMenu.mode = "sort";
        issueMenu.heading = "";
        issueMenu.items = [
            {
                value: "updated",
                label: "updated",
                about: "Most recently updated first."
            },
            {
                value: "newest",
                label: "newest",
                about: "Most recently opened first."
            },
            {
                value: "oldest",
                label: "oldest",
                about: "Opened longest ago first."
            },
            {
                value: "comments",
                label: "most comments"
            },
            {
                value: "reactions",
                label: "most +1"
            }
        ].concat(priority ? [
            {
                value: "priority",
                label: "priority",
                about: "By their priority label, then most recently updated."
            }
        ] : []);
        issueMenu.current = issueSort;
        issueMenu.show(chip.mapToItem(issueMenu, 0, chip.height + Theme.spaceXs));
    }

    function openIssueLabelMenu(chip, labels) {
        issueMenu.mode = "label";
        issueMenu.heading = "";
        issueMenu.items = labels.map(l => ({
                    value: l.name,
                    label: l.name + "  " + l.count
                }));
        issueMenu.current = issueLabel;
        issueMenu.show(chip.mapToItem(issueMenu, 0, chip.height + Theme.spaceXs));
    }

    function pickIssueMenu(value) {
        if (issueMenu.mode === "sort")
            issueSort = value;
        else
            issueLabel = value;
        fetchIssues(false);
    }

    function pickIssueLabel(label) {
        if (label === issueLabel)
            return;
        issueLabel = label;
        fetchIssues(false);
    }

    // Opens `url` in the browser if it is in the listed repository.
    function openIssueUrl(url) {
        const repo = issueList ? issueList.repo : "";
        if (repo !== "" && (url ?? "").startsWith("https://github.com/" + repo + "/"))
            Qt.openUrlExternally(url);
    }

    // An open session for issue `n`, else "": one started from it here, or
    // one whose branch names it (as strata-core's Taken works it out).
    function sessionForIssue(n) {
        const started = issueSessions[n];
        if (started && (!started.seen || sessions.some(a => a.id === started.agent)))
            return started.agent;
        const named = sessions.find(a => {
            const parts = (a.branch ?? "").toLowerCase().split(/[-_/.]/);
            if (parts.length > 1 && parts[0] === String(n))
                return true;
            for (let i = 0; i + 1 < parts.length; i++)
                if (parts[i] === "issue" && parts[i + 1] === String(n))
                    return true;
            return false;
        });
        return named ? named.id : "";
    }

    // A receipt in conversation `agent`, on its newest prompt if `fresh`:
    // the project's current intake conversation as it stands now
    // ({agent, prompts}), which a session started from it ends; else null
    // (an older conversation's receipt, or an older prompt's).
    function intakeReceipt(agent, fresh) {
        if (!fresh || !intake || intake.agent !== agent)
            return null;
        return {
            agent: agent,
            prompts: intake.prompts ?? 0
        };
    }

    // `from` (intakeReceipt's) if the conversation has had no prompt since:
    // the agent to end once the session starts, else "".
    function receiptIntake(from) {
        if (!from || !intake || intake.agent !== from.agent || (intake.prompts ?? 0) !== from.prompts)
            return "";
        return from.agent;
    }

    // Start session on a filed issue's receipt: its card, started as it
    // comes, with the project's default model. Not again while one is
    // open for it or under way: a session strata-core says has taken it
    // (one this window does not know of, e.g. after a restart of the
    // shell) is shown instead. With `from` (intakeReceipt's), the intake
    // conversation ends once the session starts, as a proposal's Start
    // ends it, unless it went on meanwhile.
    function startReceiptIssue(n, repo, from) {
        if (sessionForIssue(n) !== "" || issueLoading === n || startingIssues[n])
            return;
        openIssueCard(n, c => {
            if (c.taken && c.taken.kind === "session") {
                issueSessions = Object.assign({}, issueSessions, {
                    [n]: {
                        agent: c.taken.agent,
                        seen: false
                    }
                });
                selectTab(c.taken.agent);
                return;
            }
            startIssue(c.issue, c.title, c.branch, c.brief, "", false, receiptIntake(from));
        }, repo);
    }

    // Edit first… on the receipt: the issue's card, to change before
    // Start; `from` as startReceiptIssue's, for the card's Start.
    function editReceiptIssue(n, repo, from) {
        openIssueCard(n, c => {
            card.error = "";
            issueCard = Object.assign({}, c, {
                proposedAt: ++issueCards,
                model: null,
                fromReceipt: true,
                intakeFrom: from ?? null
            });
        }, repo);
    }

    // Fetches issue `n`'s card: shown, or handed to `then`. `repo` is the
    // repository it is from, else the listed one.
    function openIssueCard(n, then, repo) {
        if (issueLoading !== 0 || starting || startingIssues[n])
            return;
        issueLoading = n;
        const params = {
            project: projectId,
            issue: n
        };
        // The card is for the repository the row was listed from.
        if (repo)
            params.repo = repo;
        else if (issueList)
            params.repo = issueList.repo;
        StrataState.call("project.issue.card", params, (err, result) => {
            issueLoading = 0;
            if (err) {
                status = err.message;
                return;
            }
            if (then) {
                then(result);
                return;
            }
            card.error = "";
            issueCard = Object.assign({}, result, {
                proposedAt: ++issueCards,
                model: null
            });
            // Once the card has taken its room, its row stays in view.
            Qt.callLater(() => showIssueRow(n));
        });
    }

    // Scrolls the blank tab so issue `n`'s row shows above the card.
    function showIssueRow(n) {
        const row = issueListView.rowOf(n);
        if (!row)
            return;
        const top = row.mapToItem(snapshotPanel, 0, 0).y;
        const bottom = top + row.height + Theme.spaceS;
        if (bottom > snapshotView.contentY + snapshotView.height)
            snapshotView.contentY = Math.min(bottom - snapshotView.height, snapshotView.contentHeight - snapshotView.height);
        else if (top < snapshotView.contentY)
            snapshotView.contentY = Math.max(0, top - Theme.spaceS);
    }

    // Start on a row: the issue's card, started as it is; for the issue
    // whose card is open, that card as edited.
    function quickStartIssue(n) {
        if (issueCard && issueCard.issue === n && !proposal) {
            card.submit();
            return;
        }
        openIssueCard(n, c => startIssue(c.issue, c.title, c.branch, c.brief, "", false));
    }

    // Starts issue `issue`'s card; shows the new session unless
    // `background`, which leaves the issue list in view for the next.
    // With `endIntake`, the intake conversation whose receipt filed it:
    // strata-core ends it once the session starts (if it is still current
    // and unprompted since), and the tab shows the blank one after it.
    function startIssue(issue, title, branch, brief, model, background, endIntake, mode) {
        if (startingIssues[issue])
            return;
        startingIssues = Object.assign({}, startingIssues, { [issue]: true });
        if (issueCard && issueCard.issue === issue)
            card.error = "";
        const begun = beginStart();
        const params = {
            project: projectId,
            issue: issue,
            title: title,
            branch: branch,
            brief: brief
        };
        // "default" is Claude Code's, picked over the project's default.
        if (model !== "")
            params.model = model;
        if (endIntake)
            params.intake = endIntake;
        if (mode === "plan")
            params.mode = mode;
        StrataState.call("project.issue.start", params, (err, result) => {
            const left = Object.assign({}, startingIssues);
            delete left[issue];
            startingIssues = left;
            if (err) {
                // The card stays, to fix and try again.
                if (issueCard && issueCard.issue === issue)
                    card.error = err.message;
                else
                    status = err.message;
                return;
            }
            fromIntake = Object.assign({}, fromIntake, { [result.agent]: true });
            issueSessions = Object.assign({}, issueSessions, {
                [issue]: {
                    agent: result.agent,
                    seen: false
                }
            });
            // Another issue's card, open meanwhile, stays with its edits.
            if (issueCard && issueCard.issue === issue)
                issueCard = null;
            // Its row moves under Taken (strata-core works that out from
            // the open sessions, not GitHub, so no fetch from GitHub).
            fetchIssues(false);
            if (endIntake && result.intake)
                adoptIntake(endIntake, result.intake);
            started(result.agent, title, background, begun);
        });
    }

    // Talk it through: the intake conversation scopes the issue, reading it
    // with its own github_get (as tool output, not the user's words).
    function talkIssue() {
        if (!issueCard || !intake)
            return;
        const n = issueCard.issue;
        issueCard = null;
        StrataState.call("agent.prompt", {
            id: intake.agent,
            prompt: "Let's scope issue #" + n + " before starting it."
        }, err => {
            if (err)
                status = err.message;
        });
    }

    // Whether the selected session was started from intake (its first
    // prompt is its brief), asked once per session.
    function askBrief() {
        const a = agent;
        if (!a || !a.hosted || !a.worktree || fromIntake[a.id] !== undefined)
            return;
        const id = a.id;
        fromIntake = Object.assign({}, fromIntake, { [id]: false });
        StrataState.call("agent.brief", { agent: id }, (err, result) => {
            if (!err && result && result.intake)
                fromIntake = Object.assign({}, fromIntake, { [id]: true });
        });
    }

    // A send from tab `tab` finished. The user may have switched tabs while
    // it was in flight: clear the draft of the tab that sent, not the one
    // shown now, so nothing is lost or sent twice.
    // `sentIds`: the attachments the send took (an answer takes none). Only
    // those leave the box: one that arrived while it was on its way stays.
    function done(tab, err, sentIds) {
        sending = false;
        // Held back while the send was on its way (restoreUnsent).
        Qt.callLater(restoreUnsent);
        if (err) {
            status = err.message;
            return false;
        }
        drafts[tab] = "";
        if (sentIds && sentIds.length > 0)
            setAttached(tab, attachedOf(tab).filter(a => !sentIds.includes(a.id)));
        if (selectedId === tab)
            reply.text = "";
        status = "";
        return true;
    }

    function attachedOf(tab) {
        return tab === selectedId ? attached : attachedDrafts[tab] ?? [];
    }

    function setAttached(tab, list) {
        if (tab === selectedId)
            attached = list;
        else
            attachedDrafts[tab] = list;
    }

    // Adds a staged attachment to tab `tab`'s chips (once).
    function addAttached(tab, a) {
        const list = attachedOf(tab);
        if (!a || list.some(x => x.id === a.id))
            return;
        setAttached(tab, list.concat([a]));
        if (a.oversize && selectedId === tab)
            status = oversizeStatus(a);
    }

    // Images over the cap waiting for the user to choose (#267): none is
    // sent until it is scaled down, made a path, or removed.
    readonly property var oversized: attached.filter(a => a.oversize)

    function oversizeStatus(a) {
        return a.name + " is over 3.75 MiB: scale it down (Ctrl+Shift+S), send it as a path, or remove it";
    }

    // An oversized image's choice ("scaled" or "path"): strata-core makes
    // the replacement, under the same id. Its chip says "scaling…" meanwhile.
    function fitAttached(id, how, then) {
        const tab = selectedId;
        const a = attached.find(x => x.id === id);
        if (!a || !a.oversize || a.fitting) {
            if (then)
                then();
            return;
        }
        const swap = b => setAttached(tab, attachedOf(tab).map(x => x.id === id ? b : x));
        swap(Object.assign({}, a, {
            fitting: true
        }));
        StrataState.call("agent.attachment.fit", {
            id: id,
            as: how
        }, (err, result) => {
            if (err) {
                // No longer staged (pruned): the chip goes too, or it would
                // hold back every send.
                if (err.message.includes(" is gone"))
                    setAttached(tab, attachedOf(tab).filter(x => x.id !== id));
                else
                    swap(a);
                if (selectedId === tab)
                    status = err.message;
            } else {
                swap(result.attachment);
                if (selectedId === tab && status.startsWith(a.name + " is over"))
                    status = "";
            }
            if (then)
                then();
        });
    }

    // Ctrl+Shift+S: every image waiting scaled down, one after another
    // (a large one takes hundreds of MiB to decode).
    function scaleAll() {
        const tab = selectedId;
        const ids = oversized.filter(a => !a.fitting).map(a => a.id);
        const next = () => {
            if (selectedId === tab && ids.length > 0)
                fitAttached(ids.shift(), "scaled", next);
        };
        next();
    }

    // × on a chip: gone from the box, and unstaged. Not while a send is on
    // its way: the host may not have read it yet.
    function removeAttached(id) {
        if (sending)
            return;
        attached = attached.filter(a => a.id !== id);
        StrataState.call("agent.attachment.remove", { id: id }, () => {});
    }

    // Ctrl+V: the clipboard's image as an attachment; anything else (or
    // no strata-core) is pasted as text, as it always was. The answer takes
    // a moment (strata-core asks the clipboard, for at most 2 s): text goes
    // where the caret was when Ctrl+V was pressed, and nowhere once the tab
    // has changed.
    function pasteAttachment() {
        const tab = selectedId;
        const at = reply.caret();
        const pasteText = () => {
            if (selectedId === tab)
                reply.pasteText(at);
        };
        StrataState.call("agent.attachment.paste", {}, (err, result) => {
            if (err) {
                if (selectedId === tab)
                    status = err.message;
                pasteText();
            } else if (result && result.attachment) {
                if (selectedId === tab)
                    status = "";
                addAttached(tab, result.attachment);
            } else {
                pasteText();
            }
        });
    }

    // Files dropped on the window: each attached as strata-core makes of
    // it, or the reason it was refused.
    function attachFiles(urls) {
        const tab = selectedId;
        for (const url of urls) {
            const s = String(url);
            if (!s.startsWith("file://")) {
                status = "Only files can be attached.";
                continue;
            }
            const path = decodeURIComponent(s.slice("file://".length));
            StrataState.call("agent.attachment.add", { path: path }, (err, result) => {
                if (err)
                    status = err.message;
                else
                    addAttached(tab, result.attachment);
            });
        }
    }

    // Changes' Send now: the waiting notes as a prompt of their own (a
    // draft in the reply box stays there), then the conversation, to see
    // the agent take them.
    function sendNotes() {
        if (!agent || handedOff || sending || question || noteCount === 0)
            return;
        sending = true;
        StrataState.call("agent.prompt", {
            id: agent.id,
            prompt: ""
        }, err => {
            sending = false;
            Qt.callLater(restoreUnsent);
            status = err ? err.message : "";
        });
        showChanges(false);
    }

    // Keep planning: denies plan `id` with the reply box's text as the
    // reason; strata-core adds the plan's unsent notes.
    function keepPlanning(id) {
        if (sending || !agent || handedOff)
            return;
        const tab = selectedId;
        const text = reply.text.trim();
        sending = true;
        StrataState.call("agent.request.answer", text ? {
            id: id,
            decision: "deny",
            reason: text
        } : {
            id: id,
            decision: "deny"
        }, (err, result) => planAnswered(tab, err, result));
    }

    // A plan's answer came back. Answered already: the reply was not sent,
    // so it stays in the box.
    function planAnswered(tab, err, result) {
        if (err || !result || result.answered) {
            done(tab, err);
            return;
        }
        sending = false;
        Qt.callLater(restoreUnsent);
        status = "That plan was already answered.";
    }

    // Approve plan `id`, with the reply box's text, the design's unsent
    // notes as the user sees them (strata-core refuses if they changed),
    // and the follow-ups the card's chips ask for.
    function approvePlan(id) {
        if (sending || !agent || handedOff)
            return;
        const tab = selectedId;
        const params = {
            id: id,
            decision: "approvePlan",
            notes: notes.map(n => n.id)
        };
        if (planFollowUps !== null) {
            params.pullRequest = planPullRequest;
            params.codeReview = planCodeReview;
        }
        const text = reply.text.trim();
        if (text !== "")
            params.text = text;
        sending = true;
        StrataState.call("agent.request.answer", params, (err, result) => planAnswered(tab, err, result));
    }

    function send() {
        const text = reply.text.trim();
        const tab = selectedId;
        const ids = attached.map(a => a.id);
        // An empty box with nothing attached reopens the closed session
        // chosen beside it; with attachments, it starts a new one.
        if (tab === "new" && !text && ids.length === 0 && closedChosen >= 0) {
            reopenClosed(closedSessions[closedChosen]);
            return;
        }
        // An empty box sends only the design's notes, or the attachments
        // (strata-core takes a prompt with either and no text).
        if ((!text && !notesAlone && !attachedAlone) || sending)
            return;
        // Nothing goes while an image waits for a choice (strata-core
        // would refuse it too). An answer takes no attachments, so it
        // goes all the same.
        if (oversized.length > 0 && (tab === "new" || (!question && !plan))) {
            status = oversized[0].fitting ? oversized[0].name + " is being scaled down: send once it is done." : oversizeStatus(oversized[0]);
            return;
        }
        if (tab === "new") {
            if (!project)
                return;
            sending = true;
            const params = {
                cwd: project.path,
                prompt: text
            };
            if (ids.length > 0)
                params.attachments = ids;
            if (newModel !== "")
                params.model = newModel;
            if (newMode !== "") {
                params.permissionMode = newMode;
                // Bypass here was confirmed when it was picked.
                params.confirm = newMode === "bypassPermissions";
            }
            StrataState.call("agent.spawn", params, (err, result) => {
                if (!done(tab, err, ids))
                    return;
                AgentWindows.select(projectId, result.agent);
                // Bypass was confirmed for that agent, not the next one.
                if (newMode === "bypassPermissions")
                    newMode = "";
            });
        } else if (!agent || handedOff) {
            return;
        } else if (question) {
            if (!text)
                return;
            sending = true;
            StrataState.call("agent.request.answer", { id: question.id, text: text }, (err, result) => {
                if (done(tab, err) && result && !result.answered)
                    status = "That question was already answered.";
            });
        } else if (plan) {
            // Attachments alone do not answer a plan (an answer takes
            // none): only text or the plan's notes keep it planning.
            if (!text && planNotes === 0)
                return;
            keepPlanning(plan.id);
        } else {
            sending = true;
            const params = {
                id: agent.id,
                prompt: text
            };
            if (ids.length > 0)
                params.attachments = ids;
            const id = agent.id;
            const turn = agent.since;
            StrataState.call("agent.prompt", params, err => {
                if (done(tab, err, ids))
                    spentTurns = Object.assign({}, spentTurns, { [id]: turn });
            });
        }
    }

    // Fetches what the plan card's chips start from, once per plan.
    function loadApproval() {
        const p = plan;
        if (!p || !agent || planApprovalFor === p.id)
            return;
        const id = agent.id;
        StrataState.call("agent.design.approval", { agent: id }, (err, result) => {
            if (!plan || plan.id !== p.id)
                return;
            // Tried again in a while (strata-core restarting, say), while
            // the plan still waits.
            if (err || !result) {
                approvalRetry.restart();
                return;
            }
            planApproval = result;
            planPullRequest = result.pullRequest === true;
            planCodeReview = result.codeReview === true;
            planApprovalFor = p.id;
        });
    }

    Timer {
        id: approvalRetry

        interval: 3000
        onTriggered: win.loadApproval()
    }

    // Fetches the selected tab's slash commands: its own, or for + new (or
    // a session that has not listed them yet) another session's in the
    // project, or none.
    function loadCommands() {
        const tab = selectedId;
        if (handedOff || (tab !== "new" && !agent))
            return;
        const params = tab === "new" ? {
            project: projectId
        } : {
            id: agent.id
        };
        StrataState.call("agent.commands", params, (err, result) => {
            if (err || selectedId !== tab)
                return;
            commands = result.commands ?? [];
            const borrowed = !!result.agent && result.agent !== tab;
            const from = borrowed ? sessions.find(a => a.id === result.agent) : null;
            commandsFrom = !borrowed ? "" : from ? (from.title || from.name) : "another session";
        });
    }

    // Fetches the files of the selected tab's worktree (its directory; for
    // + new, the project's checkout), for @mentions.
    function loadFiles() {
        const tab = selectedId;
        if (handedOff || (tab !== "new" && !agent))
            return;
        const params = tab === "new" ? {
            project: projectId
        } : {
            id: agent.id
        };
        StrataState.call("agent.files", params, (err, result) => {
            if (err || selectedId !== tab)
                return;
            files = result.files ?? [];
            filesTruncated = !!result.truncated;
        });
        loadMentionClosed();
    }

    // The project's closed sessions, for references. A strata-core without
    // the list has none to offer.
    property int mentionRequest: 0
    function loadMentionClosed() {
        const r = ++mentionRequest;
        StrataState.call("agent.closed.list", {
            project: projectId
        }, (err, result) => {
            if (err || r !== mentionRequest)
                return;
            mentionClosed = result.sessions ?? [];
        });
    }

    // Takes back the replies the selected session ended without taking
    // (agent.prompt.unsent) and puts them in its reply box, before anything
    // typed there since, so they can be sent again. Only the shown tab's,
    // so nothing comes back where it would not be seen; and not while a
    // send is on its way, whose end clears the box (`done` calls this
    // again). What an intake conversation had not taken as it ended is the
    // next one's, so it comes back on the project tab (#638).
    function restoreUnsent() {
        const a = agent;
        if (!a || handedOff || sending || unsentCount === 0 || restoring !== "")
            return;
        const tab = selectedId;
        restoring = a.id;
        StrataState.call("agent.prompt.unsent", { id: a.id }, (err, result) => {
            restoring = "";
            // Another took its place meanwhile, whose own were held back.
            if (agent && agent.id !== a.id)
                Qt.callLater(restoreUnsent);
            // One being edited comes back as it was typed (#388).
            const answer = Unsent.answered(err, result, a.id, queuedEdits);
            for (const id of answer.closed)
                setQueuedEdit(id, null);
            if (answer.prompts.length > 0)
                givenBack = givenBack.concat([{ tab: tab, prompts: answer.prompts }]);
            putBack();
        });
    }

    // Replies taken back and not in their box yet: {tab, prompts}.
    property var givenBack: []
    // After `done` has cleared the box of what was sent.
    onSendingChanged: Qt.callLater(putBack)
    function putBack() {
        if (givenBack.length === 0)
            return;
        const all = givenBack;
        const placed = Unsent.place(all, sending, Object.assign({}, drafts, { [selectedId]: reply.text }));
        givenBack = placed.held;
        if (givenBack.length > 0)
            return;
        // Switched tabs meanwhile: the replies wait in that tab's draft.
        for (const tab of Object.keys(placed.texts)) {
            drafts[tab] = placed.texts[tab];
            if (tab === selectedId)
                reply.text = placed.texts[tab];
        }
        for (const back of all) {
            // Their attachments come back as chips while still staged.
            for (const file of Unsent.attachments(back.prompts))
                addAttached(back.tab, file);
            const said = Unsent.status(back.prompts, back.tab === "intake");
            if (back.tab === selectedId && said !== "")
                status = said;
        }
    }

    // Withdraws a queued reply the agent has not taken yet. Too late, it
    // stays: the conversation shows it once the agent has it.
    function cancelQueued(uuid) {
        const a = agent;
        if (!a || handedOff)
            return;
        StrataState.call("agent.prompt.cancel", {
            id: a.id,
            uuid: uuid
        }, (err, result) => {
            if (err)
                status = err.message;
            else if (result && !result.cancelled)
                status = "Too late to cancel: the agent already took that reply.";
            else if (queuedEdits[a.id] && queuedEdits[a.id].uuid === uuid)
                setQueuedEdit(a.id, null);
        });
    }

    function setQueuedEdit(id, edit) {
        const next = Object.assign({}, queuedEdits);
        if (edit)
            next[id] = edit;
        else
            delete next[id];
        queuedEdits = next;
    }

    // Edits a queued reply (#388): holds it, and the ones after it, so the
    // agent cannot take them meanwhile, and opens it as an editor with its
    // whole text. Too late, it stays where it is and says so; nothing has
    // been typed yet.
    function editQueued(uuid) {
        const a = agent;
        if (!a || handedOff || queuedBusy !== "")
            return;
        const open = queuedEdits[a.id];
        if (open) {
            if (open.uuid !== uuid)
                status = "Save or keep the reply you are editing first.";
            return;
        }
        queuedBusy = a.id;
        StrataState.call("agent.prompt.hold", {
            id: a.id,
            uuid: uuid
        }, (err, result) => {
            queuedBusy = "";
            const shown = agent && agent.id === a.id;
            if (err) {
                if (shown)
                    status = err.message;
                return;
            }
            if (!result || !result.held) {
                if (shown)
                    status = "Too late to edit: the agent already took that reply.";
                return;
            }
            setQueuedEdit(a.id, {
                uuid: uuid,
                text: result.text ?? ""
            });
            if (shown)
                status = result.truncated ? "Only the start of this reply was kept: what is shown is all that will be sent." : "";
        });
    }

    // Sends the held replies again, in order: the one edited with `text`
    // (when it changed), the others as they were. Refused, the editor
    // stays open with what was typed.
    function releaseQueued(uuid, text) {
        const a = agent;
        if (!a || handedOff || queuedBusy !== "")
            return;
        const params = {
            id: a.id,
            uuid: uuid
        };
        if (text !== null)
            params.text = text;
        queuedBusy = a.id;
        StrataState.call("agent.prompt.release", params, err => {
            queuedBusy = "";
            const shown = agent && agent.id === a.id;
            if (err) {
                if (shown)
                    status = err.message;
                return;
            }
            const open = queuedEdits[a.id];
            if (open && open.uuid === uuid)
                setQueuedEdit(a.id, null);
            if (shown)
                status = "";
        });
    }

    function saveQueued(uuid, text) {
        const was = (queued.find(q => q.uuid === uuid) ?? {}).text;
        releaseQueued(uuid, text === was ? null : text);
    }

    // Moves a queued reply to place `to`, oldest 0 (#389): the agent host
    // sends the replies it passes again, in the new order. Too late (the
    // agent took it, or one it would pass), it stays and says so.
    // `to` is a place among the rows shown (`queued`), which leave out some
    // the session still has (one the conversation shows already, one sent
    // to an idle agent): it goes beside the row it lands next to there.
    function moveQueued(uuid, to) {
        const a = agent;
        if (!a || handedOff || queuedBusy !== "" || !a.live)
            return;
        const rows = queued.filter(q => q.uuid !== uuid);
        const waiting = (a.live.queued ?? []).filter(q => !q.taken && q.uuid !== uuid).map(q => q.uuid);
        if (rows.length === 0)
            return;
        // Before the first row, else after the one above it.
        const above = to > 0 ? waiting.indexOf(rows[Math.min(to, rows.length) - 1].uuid) : -1;
        const place = to > 0 ? (above < 0 ? -1 : above + 1) : waiting.indexOf(rows[0].uuid);
        if (place < 0)
            return;
        queuedBusy = a.id;
        StrataState.call("agent.prompt.move", {
            id: a.id,
            uuid: uuid,
            to: place
        }, (err, result) => {
            queuedBusy = "";
            if (!(agent && agent.id === a.id))
                return;
            if (err)
                status = err.message;
            else if (result && !result.moved)
                status = "Too late to move: the agent already took that reply.";
        });
    }

    // The editor's text, kept with the session.
    function queuedDraft(text) {
        if (agent && queuedEdits[agent.id])
            queuedEdits[agent.id].text = text;
    }

    function interrupt() {
        if (!agent || handedOff || !busy)
            return;
        StrataState.call("agent.interrupt", { id: agent.id }, err => {
            if (err)
                status = err.message;
        });
    }

    // Resume the agent when the usage limit that stopped it resets, or no
    // longer (#241).
    function resumeAtReset(on) {
        if (!agent)
            return;
        StrataState.call("agent.resumeAtReset", { id: agent.id, on: on }, err => {
            if (err)
                status = err.message;
        });
    }

    // ---- Closed sessions, on the + new tab (#234) ----

    // agent.closed.list's answer for this project, and the session Up/Down
    // chose ("": none). Kept by id, not by row: a reload can insert a
    // session above it (one closed meanwhile), and Enter or Delete must
    // still act on the one the user chose. Gone from the list, nothing is
    // chosen.
    property var closedSessions: []
    property int closedTotal: 0
    property string closedChosenId: ""
    readonly property int closedChosen: closedChosenId === "" ? -1 : closedSessions.findIndex(c => c.agent === closedChosenId)
    // Which loadClosed() an answer is for.
    property int closedRequest: 0
    // Changes when a session opens or closes: the list is asked again.
    readonly property string sessionIds: sessions.map(a => a.id).join(" ")
    onSessionIdsChanged: {
        if (selectedId === "new")
            loadClosed();
        loadMentionClosed();
    }

    function loadClosed() {
        const r = ++closedRequest;
        StrataState.call("agent.closed.list", { project: projectId }, (err, result) => {
            if (r !== closedRequest)
                return;
            // A strata-core without it (-32601) has no list to show.
            if (err) {
                if (err.code !== -32601)
                    status = err.message;
                return;
            }
            closedSessions = result.sessions ?? [];
            closedTotal = result.total ?? closedSessions.length;
        });
    }

    // Up/Down in the empty box: -1 is above the first row (none chosen).
    function chooseClosed(delta) {
        const n = closedSessions.length;
        if (n === 0)
            return;
        const at = Math.max(-1, Math.min(n - 1, closedChosen + delta));
        closedChosenId = at < 0 ? "" : closedSessions[at].agent;
    }

    function reopenClosed(row) {
        if (!row || sending)
            return;
        // Not through done(): that clears the + new draft, and Reopen can be
        // clicked with a prompt half written in the box.
        sending = true;
        StrataState.call("agent.reopen", { id: row.agent }, (err, result) => {
            sending = false;
            if (err) {
                status = err.message;
                return;
            }
            status = "";
            closedChosenId = "";
            // Selected as soon as it reaches the agents part.
            AgentWindows.select(projectId, result.agent);
            if (result.transcriptOnly)
                status = "Its worktree and branch are gone: only the conversation is back.";
        });
    }

    function discardClosed(row) {
        if (row)
            deleteConfirm.show({
                id: row.agent,
                title: row.title,
                name: row.branch
            });
    }

    // ---- Session actions: the tab menu and its keys (the CLI has them as
    // `strata agent stop`, `rename`, `forget` and `discard`) ----

    function report(err) {
        if (err)
            status = err.message;
    }

    function sessionAction(action, a) {
        if (!a)
            return;
        if (a.intake === true) {
            // The project tab: never forgotten, renamed or deleted here.
            if (action === "stop")
                StrataState.call("agent.stop", { id: a.id }, err => report(err));
            else if (action === "intakeClose")
                closeIntake();
            else if (action === "park")
                park();
            return;
        }
        if (action === "stop" && a.hosted)
            StrataState.call("agent.stop", { id: a.id }, err => report(err));
        else if (action === "close")
            // Stops it first; the worktree and branch stay.
            StrataState.call("agent.forget", { id: a.id }, err => report(err));
        else if (action === "rename" && a.hosted)
            startRename(a);
        else if (action === "delete" && a.hosted && a.worktree)
            deleteConfirm.show(a);
        else if (action === "design" && a.hosted && a.worktree)
            openDesignMenu(a);
    }

    // ---- Design mode ----

    // The session's designs to show again, newest opened first, and the
    // path of another file, under the header. A design's value is
    // `designPrefix` and its id; anything else is a typed path.
    readonly property string designPrefix: "\u0000design:"

    function openDesignMenu(a) {
        if (a.id !== selectedId)
            AgentWindows.select(projectId, a.id);
        designFor = a.id;
        const open = (StrataState.parts.designs ?? {})[a.id];
        StrataState.call("agent.design.list", { agent: a.id }, (err, list) => {
            if (designFor !== a.id)
                return;
            const now = Date.now();
            designMenu.items = (err ? [] : (list ?? [])).map(d => ({
                value: designPrefix + d.id,
                label: d.title || d.path,
                about: (d.missing ? "File gone · " : d.shown ? "Shown · " : "") + d.path + " · " + designAge(d.lastOpenedAt, now),
                warn: !!d.missing
            }));
            designMenu.current = open ? designPrefix + open.design : "";
            designMenu.otherText = ".strata/design/";
            designMenu.heading = "Open a design for " + (a.title || a.name) + ": one of its own, or an .html file in its worktree.";
            designMenu.show(header.mapToItem(designMenu, Theme.spaceL, header.height));
        });
    }

    // "8 min", "2 h": how long ago a design was opened.
    function designAge(at, now) {
        const secs = Math.max(0, Math.floor((now - at) / 1000));
        return secs < 60 ? "just now" : secs < 3600 ? Math.floor(secs / 60) + " min" : secs < 86400 ? Math.floor(secs / 3600) + " h" : Math.floor(secs / 86400) + " d";
    }

    function openDesign(id, value) {
        const params = value.startsWith(designPrefix) ? {
            agent: id,
            design: Number(value.slice(designPrefix.length))
        } : {
            agent: id,
            path: value
        };
        StrataState.call("agent.design.open", params, err => report(err));
    }

    function startRename(a) {
        if (a.id !== selectedId)
            AgentWindows.select(projectId, a.id);
        renaming = a.id;
        renameField.text = a.title || a.name;
        renameField.selectAll();
        renameField.forceActiveFocus();
    }

    function endRename(save) {
        const id = renaming;
        const title = renameField.text.trim();
        renaming = "";
        (reviewing ? review : reply).forceActiveFocus();
        if (save && id && title)
            StrataState.call("agent.rename", { id: id, title: title }, err => report(err));
    }

    // ---- Model and permission mode (the strip's controls, the + new tab's,
    // Shift+Tab; the CLI has them as `strata agent model` and `mode`) ----

    function modelOf(tab) {
        if (tab === "new")
            return newModel || projectModel;
        if (tab === "project")
            return projectModel || "none";
        if (tab === "proposal")
            return card.model || projectModel;
        if (tab === "sessionProposal")
            return sessionCard.model || projectModel;
        const a = agentFor(tab);
        return a ? (a.model ?? "") : "";
    }

    function modeOf(tab) {
        if (tab === "new")
            return newMode || projectMode;
        if (tab === "project")
            return projectMode || "none";
        const a = agentFor(tab);
        return a ? (a.permissionMode ?? "") : "";
    }

    // `forTab`: the proposal card's model ("proposal"), else the
    // selected tab's.
    function openModelMenu(chip, forTab) {
        pickFor = forTab ?? selectedId;
        modelMenu.heading = "";
        modelMenu.items = chips.models.map(m => ({
                    value: m,
                    label: chips.modelLabel(m),
                    about: m === "default" ? "Claude Code's default, from your settings" : m
                }));
        modelMenu.current = modelOf(pickFor) || "default";
        modelMenu.show(chip.mapToItem(modelMenu, 0, chip.height + Theme.spaceXs));
    }

    function openModeMenu(chip) {
        pickFor = selectedId;
        modeMenu.heading = "";
        modeMenu.items = chips.modes;
        modeMenu.current = modeOf(pickFor) || "default";
        modeMenu.show(chip.mapToItem(modeMenu, 0, chip.height + Theme.spaceXs));
    }

    // The project's default mode, from the + new tab, the blank project tab
    // or the proposal card: any mode but Bypass, which is confirmed per
    // agent and never a default.
    function openProjectModeMenu(chip) {
        pickFor = "project";
        modeMenu.heading = "New sessions in " + (project ? project.name : "this project") + " start in, unless you pick a mode for one:";
        modeMenu.items = [
            {
                value: "none",
                label: "Claude Code's settings",
                about: "No project default: your permissions.defaultMode decides."
            }
        ].concat(chips.modes.filter(m => m.value !== "bypassPermissions"));
        modeMenu.current = modeOf("project");
        modeMenu.show(chip.mapToItem(modeMenu, 0, chip.height + Theme.spaceXs));
    }

    // The project's default model: Claude Code's default (none), an alias
    // or a full id.
    function openProjectModelMenu(chip) {
        pickFor = "project";
        modelMenu.heading = "New sessions in " + (project ? project.name : "this project") + " start on, unless you pick a model for one:";
        modelMenu.items = [
            {
                value: "none",
                label: "Claude Code's default",
                about: "No project default: your settings decide."
            }
        ].concat(chips.models.filter(m => m !== "default").map(m => ({
                        value: m,
                        label: chips.modelLabel(m),
                        about: m
                    })));
        modelMenu.current = modelOf("project");
        modelMenu.show(chip.mapToItem(modelMenu, 0, chip.height + Theme.spaceXs));
    }

    // The + new tab's link: the project's two defaults, each opening its
    // own menu at the same place.
    function openProjectDefaultsMenu(chip) {
        defaultsMenu.from = chip;
        defaultsMenu.heading = "New sessions in " + (project ? project.name : "this project") + " start with, unless you pick for one:";
        defaultsMenu.items = [
            {
                value: "model",
                label: "Model",
                about: projectModel === "" ? "Claude Code's default" : chips.modelLabel(projectModel)
            },
            {
                value: "mode",
                label: "Permission mode",
                about: projectMode === "" ? "Claude Code's settings" : chips.modeLabel(projectMode)
            }
        ];
        defaultsMenu.current = "";
        defaultsMenu.show(chip.mapToItem(defaultsMenu, 0, chip.height + Theme.spaceXs));
    }

    // What the + new tab's link says about the project's defaults.
    function projectDefaultsText() {
        if (projectModel === "" && projectMode === "")
            return "· set project defaults";
        const picked = (projectModel !== "" && newModel !== "") || (projectMode !== "" && newMode !== "");
        if (!picked)
            return projectModel !== "" && projectMode !== "" ? "· the project's defaults · change" : "· the project's default · change";
        const set = [];
        if (projectModel !== "")
            set.push(chips.modelLabel(projectModel));
        if (projectMode !== "")
            set.push(chips.modeLabel(projectMode));
        return (set.length > 1 ? "· project defaults: " : "· project default: ") + set.join(", ");
    }

    // Where a change that a session takes at its next start is said.
    function applied(tab, what, result) {
        if (selectedId === tab && result && result.applied === "nextStart")
            status = what + " from its next prompt";
    }

    function setModel(tab, value) {
        if (tab === "new") {
            // The project's default (or, without one, Claude Code's) is "not
            // picked": anything else, Default in a project with a default
            // included, is sent, and wins over the default.
            newModel = value === (projectModel || "default") ? "" : value;
            return;
        }
        if (tab === "project") {
            StrataState.call("project.defaultModel", {
                project: projectId,
                model: value === "none" ? null : value
            }, err => report(err));
            return;
        }
        if (tab === "proposal") {
            card.model = value === (projectModel || "default") ? "" : value;
            return;
        }
        if (tab === "sessionProposal") {
            sessionCard.model = value === (projectModel || "default") ? "" : value;
            return;
        }
        const a = agentFor(tab);
        if (!a)
            return;
        StrataState.call("agent.model", { id: a.id, model: value }, (err, result) => {
            if (err)
                report(err);
            else
                applied(tab, chips.modelLabel(result.model), result);
        });
    }

    // `confirmed`: Bypass was confirmed (BypassConfirm).
    function setMode(tab, value, confirmed) {
        if (tab === "project") {
            StrataState.call("project.defaultMode", {
                project: projectId,
                mode: value === "none" ? null : value
            }, err => report(err));
            return;
        }
        const bypass = value === "bypassPermissions";
        if (bypass && !confirmed) {
            pickFor = tab;
            const a = agentFor(tab);
            bypassConfirm.show(a ? (a.title || a.name) : "");
            return;
        }
        if (tab === "new") {
            // The project's default (or, without one, Ask) is "not picked":
            // anything else, Ask in a project with a default included, is
            // sent, and wins over the default.
            newMode = value === (projectMode || "default") ? "" : value;
            return;
        }
        const target = agentFor(tab);
        if (!target)
            return;
        StrataState.call("agent.mode", {
            id: target.id,
            mode: value,
            confirm: bypass
        }, (err, result) => {
            if (err)
                report(err);
            else
                applied(tab, chips.modeLabel(result.mode), result);
        });
    }

    // Shift+Tab in the reply box.
    function cycleMode() {
        if (handedOff || (selectedId !== "new" && !agent))
            return;
        setMode(selectedId, chips.nextMode(modeOf(selectedId)), false);
    }

    // The menu under a tab: `item` is the tab.
    function openMenu(a, item) {
        if (!a)
            return;
        menu.started = intakeStarted || !!proposal;
        menu.show(a, item.mapToItem(menu, 0, item.height + Theme.spaceXs));
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.background

        // Ctrl, for Ctrl+click on a web address (Modifiers.qml): a key the
        // focused item leaves (the reply box and the text leave Ctrl alone)
        // comes up to here. Cleared when the window loses the keyboard, as
        // the release may go elsewhere. Esc the focused item leaves (a
        // card's button, a menu chip) goes to the project tab's card, as
        // from the reply box.
        Keys.onPressed: event => {
            Modifiers.ctrl = event.key === Qt.Key_Control || (event.modifiers & Qt.ControlModifier) !== 0;
            event.accepted = event.key === Qt.Key_Escape && win.escapeCard();
        }
        Keys.onReleased: event => {
            if (event.key === Qt.Key_Control)
                Modifiers.ctrl = false;
            event.accepted = false;
        }
        readonly property bool windowActive: Window.active
        onWindowActiveChanged: {
            if (!windowActive)
                Modifiers.ctrl = false;
        }
        // And from each move anywhere in the window (gaps between texts,
        // popups closed), which catches a release that went elsewhere; set
        // that way in a window without the keyboard, it is cleared when the
        // pointer leaves.
        HoverHandler {
            onPointChanged: {
                const ctrl = (point.modifiers & Qt.ControlModifier) !== 0;
                if (Modifiers.ctrl !== ctrl)
                    Modifiers.ctrl = ctrl;
            }
            onHoveredChanged: {
                if (!hovered && !parent.windowActive)
                    Modifiers.ctrl = false;
            }
        }

        // Shortcuts live on an item, so they belong to the window's keyboard.
        Shortcut {
            sequence: "Ctrl+."
            enabled: !!win.agent && win.agent.hosted && !win.modal
            onActivated: win.sessionAction("stop", win.agent)
        }
        // Not on the project tab: its conversation is never closed by a key.
        Shortcut {
            sequence: "Ctrl+W"
            enabled: !!win.agent && !win.intakeShown && !win.modal
            onActivated: win.sessionAction("close", win.agent)
        }
        Shortcut {
            sequence: "F2"
            enabled: !!win.agent && win.agent.hosted && !win.intakeShown && !win.modal
            onActivated: win.sessionAction("rename", win.agent)
        }
        Shortcut {
            sequence: "Ctrl+N"
            enabled: !win.modal
            onActivated: win.selectTab("new")
        }
        Repeater {
            model: 9

            Item {
                required property int index

                Shortcut {
                    sequence: "Ctrl+" + (parent.index + 1)
                    enabled: !win.modal
                    onActivated: win.selectNth(parent.index)
                }
            }
        }

        // Tabs: the project, each session with its state dot; then, pinned
        // at the right, + new and the agent host's chip (HostChip) while
        // the host is out of date.
        Rectangle {
            id: tabBar

            width: parent.width
            height: Theme.controlHeight + Theme.spaceS
            color: Theme.surface

            // The tabs scroll; "+ new" and the host chip (pinned) do not.
            // While they overflow, both cut edges can fade (`fade` wide):
            // the left once scrolled, the right always, with as much room
            // after the last tab so it can scroll clear of it.
            Flickable {
                id: tabFlick

                readonly property real fade: Theme.spaceXxl
                readonly property bool overflowing: tabs.implicitWidth > width

                // Scrolls the selected tab fully into view.
                function reveal() {
                    let item = win.intakeShown ? projectTab : null;
                    for (let i = 0; !item && i < tabs.children.length; i++) {
                        const c = tabs.children[i];
                        if (c.key !== undefined && c.key === win.selectedId)
                            item = c;
                    }
                    if (!overflowing) {
                        scrollTo.stop();
                        contentX = 0;
                        return;
                    }
                    if (!item)
                        return;
                    const left = Math.max(0, item.x - fade);
                    const right = item.x + item.width + fade - width;
                    const to = contentX > left ? left : contentX < right ? right : contentX;
                    scrollTo.to = Math.max(0, Math.min(to, contentWidth - width));
                    scrollTo.restart();
                }

                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceM
                anchors.right: pinned.left
                anchors.rightMargin: Theme.spaceXs
                height: parent.height
                contentWidth: tabs.implicitWidth + (overflowing ? fade : 0)
                flickableDirection: Flickable.HorizontalFlick
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                onWidthChanged: Qt.callLater(reveal)
                Component.onCompleted: Qt.callLater(reveal)

                Connections {
                    target: win

                    function onSelectedIdChanged() {
                        Qt.callLater(tabFlick.reveal);
                    }
                }

                Connections {
                    target: tabs

                    function onImplicitWidthChanged() {
                        Qt.callLater(tabFlick.reveal);
                    }
                }

                NumberAnimation {
                    id: scrollTo

                    target: tabFlick
                    property: "contentX"
                    duration: Theme.motionMove(Theme.motionFast)
                    easing.type: Easing.OutCubic
                }

                Row {
                    id: tabs

                    height: parent.height
                    spacing: Theme.spaceXs

                    // The project: its intake conversation.
                    Tab {
                        id: projectTab

                        anchors.verticalCenter: parent.verticalCenter
                        label: win.project ? win.project.name : ""
                        pinned: true
                        pin: win.project && typeof win.project.color === "number" ? Theme.projectColor(win.project.color) : Theme.subtle
                        dotColor: pin
                        on: win.intakeShown
                        badge: on ? "transparent" : win.intakeBadge
                        menuOpen: !!menu.agent && !!win.intakeAgent && menu.agent.id === win.intakeAgent.id
                        onClicked: win.selectTab("intake")
                        onMenuRequested: win.openMenu(win.intakeAgent, projectTab)
                    }

                    Item {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.spaceM
                        height: projectTab.height * 0.6

                        Rectangle {
                            anchors.centerIn: parent
                            width: Theme.hairline
                            height: parent.height
                            color: Theme.muted
                        }
                    }

                    Repeater {
                        model: sessionTabs

                        Tab {
                            id: tab

                            // The agent's id, and the agent: null once it
                            // has left the part (its tab goes right after).
                            required property string key
                            readonly property var agent: win.sessions.find(a => a.id === key) ?? null

                            anchors.verticalCenter: parent.verticalCenter
                            label: agent ? agent.title || agent.name : ""
                            on: key === win.selectedId
                            dotColor: agent ? win.stateColor(agent) : Theme.text3
                            spinning: !!agent && agent.hosted && agent.state === "running"
                            menuOpen: !!menu.agent && menu.agent.id === key
                            onClicked: win.selectTab(key)
                            onMenuRequested: {
                                if (agent)
                                    win.openMenu(agent, tab);
                            }
                            onCloseRequested: {
                                if (agent)
                                    win.sessionAction("close", agent);
                            }
                        }
                    }
                }
            }

            Rectangle {
                visible: tabFlick.overflowing && tabFlick.contentX > 0
                anchors.left: tabFlick.left
                width: tabFlick.fade
                height: parent.height
                gradient: Gradient {
                    orientation: Gradient.Horizontal

                    GradientStop {
                        position: 0
                        color: Theme.surface
                    }
                    GradientStop {
                        position: 1
                        color: Qt.alpha(Theme.surface, 0)
                    }
                }
            }

            Rectangle {
                visible: tabFlick.overflowing
                anchors.right: tabFlick.right
                width: tabFlick.fade
                height: parent.height
                gradient: Gradient {
                    orientation: Gradient.Horizontal

                    GradientStop {
                        position: 0
                        color: Qt.alpha(Theme.surface, 0)
                    }
                    GradientStop {
                        position: 1
                        color: Theme.surface
                    }
                }
            }

            Row {
                id: pinned

                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                Rectangle {
                    id: newTab

                    readonly property bool on: win.selectedId === "new"

                    anchors.verticalCenter: parent.verticalCenter
                    width: newLabel.implicitWidth + 2 * Theme.spaceM
                    height: newLabel.implicitHeight + 2 * Theme.spaceXs
                    radius: Theme.radiusRow
                    color: on ? Theme.surfaceHigh : "transparent"
                    border.width: Theme.hairline
                    border.color: Theme.muted

                    Text {
                        id: newLabel

                        anchors.centerIn: parent
                        textFormat: Text.PlainText
                        text: "+ new"
                        color: newTab.on ? Theme.foreground : Theme.text3
                        font: Theme.label
                    }

                    MouseArea {
                        anchors.fill: parent
                        onClicked: win.selectTab("new")
                    }
                }

                // The agent host runs another build than strata-core
                // (agents/upgrade.rs). Folds when the tabs do not fit
                // beside its full label.
                HostChip {
                    id: hostChip

                    anchors.verticalCenter: parent.verticalCenter
                    compact: tabs.implicitWidth + Theme.spaceXs + newTab.width + pinned.spacing + fullWidth > tabBar.width - 2 * Theme.spaceM
                    active: hostPop.open
                    onClicked: hostPop.toggle(hostChip)
                    onHoveredChanged: hostPop.peek(hostChip, hovered && iconOnly)
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }
        }

        // The session: its name and worktree, and Conversation | Changes.
        Item {
            id: header

            anchors.top: tabBar.bottom
            width: parent.width
            height: Theme.controlHeight + Theme.spaceS

            Row {
                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceL + Theme.spaceXs
                anchors.right: intakeHead.visible ? intakeHead.left : viewSwitch.left
                anchors.rightMargin: Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceM
                clip: true

                Text {
                    id: who

                    visible: win.intakeShown || !win.agent || win.renaming !== win.agent.id
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.intakeShown ? (win.project ? win.project.name : "") : win.agent ? win.agentTitle : "New agent in " + (win.project ? win.project.name : "")
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                }

                // Rename (F2, or the tab menu): Enter keeps it, Esc does not.
                Rectangle {
                    visible: !win.intakeShown && !!win.agent && win.renaming === win.agent.id
                    anchors.verticalCenter: parent.verticalCenter
                    width: visible ? Theme.paletteWidth * 0.4 : 0
                    height: renameField.implicitHeight + Theme.spaceXs
                    radius: Theme.radiusChip
                    color: "transparent"
                    border.width: Theme.hairline
                    border.color: Theme.accent

                    TextInput {
                        id: renameField

                        anchors.fill: parent
                        anchors.leftMargin: Theme.spaceXs
                        anchors.rightMargin: Theme.spaceXs
                        verticalAlignment: TextInput.AlignVCenter
                        clip: true
                        // Titles are cut to 60 characters anyway.
                        maximumLength: 120
                        color: Theme.foreground
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.background
                        font: Theme.withFont(Theme.body, { weight: Font.DemiBold })

                        Keys.onPressed: event => {
                            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                win.endRename(true);
                            else if (event.key === Qt.Key_Escape)
                                win.endRename(false);
                            else
                                return;
                            event.accepted = true;
                        }
                        onActiveFocusChanged: {
                            if (!activeFocus && win.renaming !== "")
                                win.endRename(false);
                        }
                    }
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.intakeShown ? "project intake · main checkout · read-only" : win.agent ? (win.agent.worktree ? "worktree " + win.shortPath(win.agent.worktree) : win.shortPath(win.agent.cwd)) : "starts in a new worktree and branch"
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            // The project tab's: the model and "new conversation" while it
            // is blank (a click opens the model menu), then the
            // conversation's prompts and spend, Park and Close.
            Row {
                id: intakeHead

                visible: win.intakeShown && !!win.intakeAgent
                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: {
                        if (!win.intakeAgent)
                            return "";
                        if (!win.intakeStarted)
                            return chips.modelLabel(win.intakeAgent.model ?? "") + " · new conversation";
                        const conv = win.conversation;
                        const bits = ["turn " + Math.max(1, conv ? conv.prompts : 0)];
                        if (conv && conv.spentUsd >= 0)
                            bits.push("$" + conv.spentUsd.toFixed(2) + " est.");
                        return bits.join(" · ");
                    }
                    color: modelArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.hint

                    MouseArea {
                        id: modelArea

                        anchors.fill: parent
                        enabled: !win.intakeStarted
                        hoverEnabled: true
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: win.openModelMenu(parent)
                    }
                }

                ChatButton {
                    visible: win.intakeStarted
                    anchors.verticalCenter: parent.verticalCenter
                    label: "Park"
                    onClicked: win.park()
                }

                ChatButton {
                    visible: win.intakeStarted
                    anchors.verticalCenter: parent.verticalCenter
                    label: "Close"
                    onClicked: win.closeIntake()
                }
            }

            // Conversation | Changes, for a session with a worktree.
            Rectangle {
                id: viewSwitch

                visible: !!win.agent && !!win.agent.worktree
                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                width: visible ? views.implicitWidth + 2 * Theme.hairline + Theme.spaceXs : 0
                height: views.implicitHeight + 2 * Theme.hairline + Theme.spaceXs
                radius: Theme.radiusRow
                color: "transparent"
                border.width: Theme.hairline
                border.color: Theme.surfaceHigh

                Row {
                    id: views

                    anchors.centerIn: parent
                    spacing: Theme.hairline

                    Repeater {
                        model: [
                            {
                                label: "Conversation",
                                changes: false
                            },
                            {
                                label: "Changes",
                                changes: true
                            }
                        ]

                        Rectangle {
                            id: view

                            required property var modelData
                            readonly property bool on: win.reviewing === modelData.changes

                            width: viewLabel.implicitWidth + 2 * Theme.spaceS
                            height: viewLabel.implicitHeight + Theme.spaceXs
                            radius: Theme.radiusChip
                            color: on ? Theme.surfaceHigh : viewArea.containsMouse ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"

                            Text {
                                id: viewLabel

                                anchors.centerIn: parent
                                textFormat: Text.PlainText
                                text: view.modelData.label
                                color: view.on ? Theme.foreground : Theme.text3
                                font: Theme.label
                            }

                            MouseArea {
                                id: viewArea

                                anchors.fill: parent
                                hoverEnabled: true
                                onClicked: win.showChanges(view.modelData.changes)
                            }
                        }
                    }
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }
        }

        // What the session is doing: its state, tool and turn, and its
        // sub-agents and background tasks.
        StatusStrip {
            id: strip

            visible: !!win.agent && (!win.intakeShown || win.intakeStarted)
            anchors.top: header.bottom
            width: parent.width
            height: visible ? implicitHeight : 0
            agent: win.agent
            onStop: win.interrupt()
            onResumeAtReset: on => win.resumeAtReset(on)
            designOpen: !!win.design
            onDesignClicked: AgentWindows.focusDesign(win.agent.id, message => win.status = message)
            onModelClicked: chip => win.openModelMenu(chip)
            onModeClicked: chip => win.openModeMenu(chip)
        }

        // Each kept tab's conversation; the selected one shows.
        Repeater {
            model: kept

            Conversation {
                id: conv

                // agentId: the model's (a required property).
                readonly property bool shown: !!win.agent && win.agent.id === agentId

                // Kept while the project tab is blank, so it already
                // follows the conversation when the first prompt goes.
                visible: shown && !win.reviewing && (!win.intakeShown || win.intakeStarted)
                anchors.top: strip.bottom
                anchors.bottom: win.dock ? win.dock.top : reply.top
                anchors.bottomMargin: win.dock ? Theme.spaceM : 0
                width: parent.width
                pending: win.pendingFor[agentId] ?? ({})
                planShown: shown && win.planShown
                planNotes: shown ? win.planNotes : 0
                planFollowUps: shown ? win.planFollowUps : null
                onApprovePlan: id => win.approvePlan(id)
                onPlanFollowUpToggled: which => {
                    if (which === "pullRequest")
                        win.planPullRequest = !win.planPullRequest;
                    else if (which === "codeReview")
                        win.planCodeReview = !win.planCodeReview;
                }
                onKeepPlanning: id => win.keepPlanning(id)
                fromIntake: win.fromIntake[agentId] === true
                // A filed issue's receipt line, as the write card's.
                issueSession: n => win.sessionForIssue(n)
                liveSession: id => id !== "" && win.sessions.some(a => a.id === id) ? id : ""
                sessionInfo: id => {
                    const a = win.sessions.find(x => x.id === id);
                    return a ? {
                        title: a.title || a.name,
                        state: a.state,
                        review: a.awaitingReview === true
                    } : null;
                }
                // An open session's tab, else the + new tab with the closed
                // one chosen in its list.
                onOpenSessionRef: (agent, live) => {
                    if (live) {
                        win.selectTab(agent);
                        return;
                    }
                    win.selectTab("new");
                    // After the tab change, which clears the choice.
                    Qt.callLater(() => win.closedChosenId = agent);
                }
                issueStarting: n => win.issueLoading === n || win.startingIssues[n] === true
                onReceiptStartSession: (n, repo) => win.startReceiptIssue(n, repo, win.intakeReceipt(agentId, true))
                onReceiptEditSession: (n, repo, fresh) => win.editReceiptIssue(n, repo, win.intakeReceipt(agentId, fresh))
                onReceiptOpenSession: agent => win.selectTab(agent)
                onReceiptOpenUrl: url => win.openGithubUrl(url)
                // A resync's fresh history waits until the tab shows.
                active: shown
                onRequestReleased: reply.forceActiveFocus()

                onShownChanged: {
                    if (shown)
                        win.conversation = conv;
                }
                Component.onCompleted: {
                    if (shown)
                        win.conversation = conv;
                }
                Component.onDestruction: {
                    if (win.conversation === conv)
                        win.conversation = null;
                }
            }
        }

        // The project tab, blank: the snapshot, or why there is none.
        Flickable {
            id: snapshotView

            visible: win.intakeShown && !win.intakeStarted
            anchors.top: header.bottom
            anchors.bottom: win.dock ? win.dock.top : reply.top
            width: parent.width
            contentHeight: Math.max(snapshotPanel.implicitHeight, height)
            boundsBehavior: Flickable.StopAtBounds
            clip: true

            IntakeSnapshot {
                id: snapshotPanel

                visible: win.intakeError === ""
                width: snapshotView.width
                height: snapshotView.contentHeight
                snapshot: win.intake ? win.intake.snapshot ?? null : null
                ideas: win.ideas
                agents: StrataState.parts.agents ?? []
                onOpenSession: id => win.selectTab(id)
                onResumeIdea: id => win.resumeIdea(id)
                onDropIdea: id => win.dropIdea(id)
                projectName: win.project ? win.project.name : ""
                defaultMode: win.projectMode === "" ? "" : chips.modeLabel(win.projectMode)
                onDefaultModeClicked: link => win.openProjectModeMenu(link)
                issuesShown: win.issuesShown

                IssueList {
                    id: issueListView

                    width: snapshotPanel.width
                    list: win.issueList
                    error: win.issueErrorHidden ? null : win.issueError
                    loading: win.issuesLoading
                    sort: win.issueSort
                    label: win.issueLabel
                    chipLabels: win.issueChips
                    chipTotal: win.issueChipTotal
                    loadingIssue: win.issueLoading
                    selectedIssue: win.issueCard && !win.proposal ? win.issueCard.issue : 0
                    agents: StrataState.parts.agents ?? []
                    now: win.issueNow
                    onRefresh: win.fetchIssues(true)
                    onSortClicked: chip => win.openIssueSortMenu(chip)
                    onLabelPicked: label => win.pickIssueLabel(label)
                    onMoreLabelsClicked: (chip, labels) => win.openIssueLabelMenu(chip, labels)
                    onOpenCard: n => win.openIssueCard(n, null)
                    onQuickStart: n => win.quickStartIssue(n)
                    onOpenUrl: url => win.openIssueUrl(url)
                    onOpenSession: id => win.selectTab(id)
                }
            }

            Text {
                visible: win.intakeError !== ""
                x: Theme.spaceL + Theme.spaceXs
                y: Theme.spaceXl
                width: parent.width - 2 * x
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "Project intake is not available here: " + win.intakeError
                color: Theme.text2
                font: Theme.body
            }
        }

        // The orchestrator's proposal, editable until Start.
        ProposalCard {
            id: card

            visible: win.intakeShown && !!win.cardProposal
            anchors.bottom: reply.top
            anchors.bottomMargin: Theme.spaceS
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            height: visible ? implicitHeight : 0
            proposal: win.cardProposal
            issue: !win.proposal && win.issueCard ? win.issueCard.issue : 0
            issueUrl: !win.proposal && win.issueCard ? win.issueCard.url : ""
            starting: win.proposal ? win.starting : win.startingIssues[issue] === true
            // Not picked: Start takes the project's default model.
            modelLabel: m => chips.modelLabel(m === "" ? (win.projectModel || "default") : m)
            onStart: (title, branch, brief, model) => startCard(title, branch, brief, model, false)
            onStartInBackground: (title, branch, brief, model) => startCard(title, branch, brief, model, true)

            function startCard(title, branch, brief, model, background) {
                if (card.issue > 0)
                    win.startIssue(card.issue, title, branch, brief, model, background, win.issueCard && win.issueCard.issue === card.issue ? win.receiptIntake(win.issueCard.intakeFrom) : "", card.mode);
                else
                    win.startProposal(title, branch, brief, model, background, card.mode);
            }
            // A prompt on its way counts: Esc then must not close the card
            // the user is refining.
            busy: (win.busy || win.sending) && !win.handedOff
            onInterrupt: win.interrupt()
            onKeepTalking: reply.forceActiveFocus()
            onDiscard: {
                win.dismissProposal();
                reply.forceActiveFocus();
            }
            onPark: win.park()
            onTalkItThrough: win.talkIssue()
            onDismiss: {
                win.issueCard = null;
                reply.forceActiveFocus();
            }
            onOpenIssue: url => win.openIssueUrl(url)
            onModelClicked: chip => win.openModelMenu(chip, "proposal")
            // Start takes the project's default mode: the card shows it and
            // changes it, through the + new tab's menu.
            defaultMode: win.projectMode === "" ? "" : chips.modeLabel(win.projectMode)
            onModeClicked: chip => win.openProjectModeMenu(chip)
        }

        // A session tab's own proposal (`propose_session` from a regular
        // session), editable until Start; Close tells the session.
        ProposalCard {
            id: sessionCard

            objectName: "sessionProposal"
            fromSession: true
            visible: !!win.sessionProposal && !win.handedOff
            anchors.bottom: reply.top
            anchors.bottomMargin: Theme.spaceS
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            height: visible ? implicitHeight : 0
            proposal: win.sessionProposal
            starting: !!win.agent && win.sessionStarting === win.agent.id
            modelLabel: m => chips.modelLabel(m === "" ? (win.projectModel || "default") : m)
            onStart: (title, branch, brief, model) => win.startSessionProposal(title, branch, brief, model, false, sessionCard.mode)
            onStartInBackground: (title, branch, brief, model) => win.startSessionProposal(title, branch, brief, model, true, sessionCard.mode)
            busy: (win.busy || win.sending) && !win.handedOff
            onInterrupt: win.interrupt()
            onKeepTalking: reply.forceActiveFocus()
            onDiscard: {
                win.dismissSessionProposal();
                reply.forceActiveFocus();
            }
            onModelClicked: chip => win.openModelMenu(chip, "sessionProposal")
            defaultMode: win.projectMode === "" ? "" : chips.modeLabel(win.projectMode)
            onModeClicked: chip => win.openProjectModeMenu(chip)
        }

        // The orchestrator's GitHub write, posted only on Approve; then its
        // receipt until the next prompt.
        GithubWriteCard {
            id: writeCard

            visible: win.intakeShown && !card.visible && !win.intakeMessage && (!!win.githubWrite || !!win.githubReceipt)
            anchors.bottom: reply.top
            anchors.bottomMargin: Theme.spaceS
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            height: visible ? implicitHeight : 0
            write: win.githubWrite
            receipt: win.githubReceipt
            approving: win.githubApproving
            onApprove: fields => win.approveGithubWrite(fields)
            onDecline: win.declineGithubWrite()
            onOpenUrl: url => win.openGithubUrl(url)
            sessionAgent: win.receiptSession
            startingSession: win.receiptIssue > 0 && (win.issueLoading === win.receiptIssue || win.startingIssues[win.receiptIssue] === true)
            onStartSession: (issue, repo) => win.startReceiptIssue(issue, repo, win.intakeReceipt(win.intake ? win.intake.agent : "", true))
            onEditSession: (issue, repo) => win.editReceiptIssue(issue, repo, win.intakeReceipt(win.intake ? win.intake.agent : "", true))
            onOpenSession: agent => win.selectTab(agent)
        }

        // The orchestrator's message to a running session, sent only on
        // Send; then its receipt until the next prompt.
        MessageCard {
            id: messageCard

            objectName: "messageCard"
            visible: win.intakeShown && !card.visible && (!!win.intakeMessage || (!!win.intakeMessageReceipt && !writeCard.visible))
            anchors.bottom: reply.top
            anchors.bottomMargin: Theme.spaceS
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            height: visible ? implicitHeight : 0
            message: win.intakeMessage
            receipt: win.intakeMessageReceipt
            agents: StrataState.parts.agents ?? []
            sending: win.messageSending
            onSend: (agent, text) => win.sendIntakeMessage(agent, text)
            onDecline: win.declineIntakeMessage()
            onOpenSession: agent => win.selectTab(agent)
        }

        DiffReview {
            id: review

            visible: win.reviewing
            anchors.top: strip.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            agent: win.reviewing ? win.agent : null
            notes: win.reviewing && !win.handedOff ? win.reviewNotes : []
            canSend: !win.sending && !win.handedOff && !win.question
            onLeave: win.showChanges(false)
            onSendNotes: win.sendNotes()
            onCycle: delta => win.cycle(delta)
        }

        // The + new tab: what happens when you press Enter, and the model
        // and mode it starts with.
        Column {
            visible: win.selectedId === "new"
            anchors.top: header.bottom
            anchors.topMargin: Theme.spaceXl
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            spacing: Theme.spaceM

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: win.selectedId === "new" ? "Type a prompt below and press Enter to start an agent in " + (win.project ? win.project.name : "this project") + ". It works in its own git worktree, on a branch of its own, and keeps working when this window is closed." : ""
                color: Theme.text2
                font: Theme.body
            }

            Row {
                visible: win.selectedId === "new"
                spacing: Theme.spaceS

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Starts with"
                    color: Theme.text3
                    font: Theme.hint
                }

                // Also where the labels and lists come from (`chips`).
                ModelMode {
                    id: chips

                    anchors.verticalCenter: parent.verticalCenter
                    model: win.modelOf("new")
                    mode: win.modeOf("new")
                    onModelClicked: chip => win.openModelMenu(chip)
                    onModeClicked: chip => win.openModeMenu(chip)
                }

                // The project's default model and mode, and where they are
                // changed.
                Text {
                    id: projectDefaultsLink

                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.projectDefaultsText()
                    color: projectDefaultsArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.hint

                    MouseArea {
                        id: projectDefaultsArea

                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: win.openProjectDefaultsMenu(projectDefaultsLink)
                    }
                }
            }

            // Closed sessions, scrolling in the room the form leaves.
            Flickable {
                id: closedView

                visible: win.selectedId === "new" && win.closedSessions.length > 0
                width: parent.width
                height: Math.max(0, reply.y - (parent.y + y) - Theme.spaceL)
                contentHeight: closedList.implicitHeight
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                ClosedSessions {
                    id: closedList

                    width: closedView.width
                    sessions: win.closedSessions
                    total: win.closedTotal
                    chosen: win.closedChosen
                    onChoose: index => {
                        win.closedChosenId = win.closedSessions[index]?.agent ?? "";
                        reply.forceActiveFocus();
                    }
                    onReopen: row => win.reopenClosed(row)
                    onDiscard: row => win.discardClosed(row)
                    onChosenChanged: {
                        // Keep the chosen row in view.
                        let item = null;
                        for (let i = 0, n = -1; i < closedList.children.length && !item; i++) {
                            if (closedList.children[i].objectName === "closedSession" && ++n === chosen)
                                item = closedList.children[i];
                        }
                        if (!item)
                            return;
                        if (item.y < closedView.contentY)
                            closedView.contentY = item.y;
                        else if (item.y + item.height > closedView.contentY + closedView.height)
                            closedView.contentY = item.y + item.height - closedView.height;
                    }
                }
            }
        }

        // The reply box (Composer), its key hints and the slash-command
        // popup.
        Composer {
            id: reply

            visible: !win.reviewing
            // Has the keyboard whenever the window does.
            focus: true
            anchors.bottom: parent.bottom
            width: parent.width
            height: implicitHeight
            readOnly: win.handedOff || win.sending
            busy: win.busy && !win.handedOff
            asking: !!win.question || !!win.plan
            // Fenced code's colours, from strata-core's highlighter.
            highlighter: (blocks, done) => StrataState.call("code.highlight", {
                    blocks: blocks
                }, done)
            moreKeys: {
                const out = [];
                if (win.plan && win.selectedId !== "new" && !win.handedOff)
                    out.push({
                        key: "Ctrl+Enter",
                        label: win.planNotes > 0 ? "approve with notes" : win.plan.ownDesign ? "approve design" : "approve plan"
                    });
                if (win.oversized.some(a => !a.fitting))
                    out.push({
                        key: "Ctrl+Shift+S",
                        label: "scale down"
                    });
                if (win.selectedId === "new" && win.closedSessions.length > 0)
                    return out.concat(win.closedChosen >= 0 ? [{
                                key: "Del",
                                label: "discard"
                            }] : [{
                                key: "↑↓",
                                label: "closed sessions"
                            }]);
                if (!win.intakeShown) {
                    if (sessionCard.visible && !win.plan)
                        out.push({
                            key: "Ctrl+Enter",
                            label: "start the proposal"
                        });
                    return out;
                }
                if (win.cardProposal)
                    out.push({
                        key: "Ctrl+Enter",
                        label: win.proposal ? "start the proposal" : "start the issue"
                    });
                out.push({
                    key: "Ctrl+N",
                    label: "+ new (skip intake)"
                });
                return out;
            }
            // Never the GitHub write card's: Ctrl+Enter here sends what is
            // typed (a "no, don't close it" must not close it). The card's
            // own fields and its button approve.
            ctrlSubmits: (win.intakeShown && !!win.cardProposal) || (!!win.plan && win.selectedId !== "new") || sessionCard.visible
            onCtrlSubmit: background => {
                if (win.plan && win.selectedId !== "new")
                    win.approvePlan(win.plan.id);
                else if (sessionCard.visible)
                    sessionCard.submit(background);
                else
                    card.submit(background);
            }
            sendLabel: win.selectedId === "new" ? (win.closedChosen >= 0 && reply.text.trim() === "" ? "reopen" : "start") : win.question ? "answer" : win.plan ? (win.plan.ownDesign ? "keep designing" : "keep planning") + (win.planNotes > 0 ? " with " + win.planNotes + (win.planNotes === 1 ? " note" : " notes") : "") : win.noteCount > 0 ? "send with " + win.noteCount + (win.noteCount === 1 ? " note" : " notes") : "send"
            notes: win.handedOff ? [] : win.notes
            reviewNotes: win.handedOff ? [] : win.reviewNotes
            reviewBranch: win.agent ? win.agent.branch ?? "" : ""
            queued: win.queued
            queuedEdit: win.queuedEdit && win.queued.some(q => q.uuid === win.queuedEdit.uuid) ? win.queuedEdit : null
            queuedSaving: !!win.agent && win.queuedBusy === win.agent.id
            attachments: win.handedOff ? [] : win.attached
            notesPath: win.design ? win.design.path : ""
            sendsEmpty: (win.notesAlone || win.attachedAlone) && !win.handedOff
            status: win.status !== "" ? win.status : win.sending ? "Sending…" : win.notice
            statusIsError: win.status !== ""
            commands: win.commands
            commandsFrom: win.commandsFrom
            files: win.files
            filesTruncated: win.filesTruncated
            sessions: win.handedOff ? [] : win.mentionSessions
            suggestion: win.agent && win.selectedId !== "new" && !win.handedOff && win.spentTurns[win.agent.id] !== win.agent.since ? (win.agent.suggestion ?? "") : ""
            placeholder: {
                if (win.selectedId === "new")
                    return "What should the new agent do?";
                if (!win.agent)
                    return "";
                if (win.intakeShown && !win.question)
                    return win.proposal ? "Edit the proposal above, or keep talking…" : win.issueCard && !win.intakeStarted ? "Edit the card above, or talk it through with intake…" : win.intakeStarted ? "Reply to the orchestrator…" : "Describe something you want to work on, or ask about the project…";
                if (win.handedOff)
                    return "Continues in a terminal.";
                if (win.question)
                    return "Answer the question…";
                if (win.plan)
                    return win.plan.ownDesign ? "What should change in the design?" : "What should change in the plan?";
                if (win.sessionProposal)
                    return "Edit the proposal above, or keep talking…";
                return "Reply…";
            }
            picking: win.selectedId === "new" && win.closedSessions.length > 0
            onPick: delta => win.chooseClosed(delta)
            onPickDelete: {
                if (win.closedChosen >= 0)
                    win.discardClosed(win.closedSessions[win.closedChosen]);
            }
            onSubmit: win.send()
            // Esc (or the stop button, only while busy): the project tab's
            // card, which interrupts a running turn first, else the turn.
            onStop: {
                if (!win.escapeCard())
                    win.interrupt();
            }
            onCycle: delta => win.cycle(delta)
            onCycleMode: win.cycleMode()
            onCommandsWanted: win.loadCommands()
            onFilesWanted: win.loadFiles()
            onRemoveNote: id => StrataState.call("design.note.remove", {
                    agent: win.agent.id,
                    id: id
                }, err => win.report(err))
            onCancelQueued: uuid => win.cancelQueued(uuid)
            onEditQueued: uuid => win.editQueued(uuid)
            onSaveQueued: (uuid, text) => win.saveQueued(uuid, text)
            onKeepQueued: uuid => win.releaseQueued(uuid, null)
            onQueuedDraft: text => win.queuedDraft(text)
            onMoveQueued: (uuid, to) => win.moveQueued(uuid, to)
            onRemoveAttachment: id => win.removeAttached(id)
            onPasteWanted: win.pasteAttachment()
            onFitAttachment: (id, how) => win.fitAttached(id, how)
            onScaleWanted: win.scaleAll()
            onClearDesignNotes: StrataState.call("design.note.clear", {
                    agent: win.agent.id
                }, err => win.report(err))
            onRemoveReviewNote: id => StrataState.call("review.note.remove", {
                    agent: win.agent.id,
                    id: id
                }, err => win.report(err))
            onClearReviewNotes: StrataState.call("review.note.clear", {
                    agent: win.agent.id
                }, err => win.report(err))
            onClearNotes: {
                if (win.notes.length > 0)
                    reply.clearDesignNotes();
                if (win.reviewNotes.length > 0)
                    reply.clearReviewNotes();
            }
        }

        HostPopover {
            id: hostPop

            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }

        SessionMenu {
            id: menu

            onPicked: (action, a) => win.sessionAction(action, a)
            onClosed: {
                if (win.renaming === "" && !deleteConfirm.open)
                    (win.reviewing ? review : reply).forceActiveFocus();
            }
        }

        DeleteConfirm {
            id: deleteConfirm

            onClosed: {
                (win.reviewing ? review : reply).forceActiveFocus();
                // A closed session discarded from the + new tab leaves it.
                if (win.selectedId === "new")
                    win.loadClosed();
            }
            onFailed: message => win.status = message
        }

        PickMenu {
            id: modelMenu

            other: "A full model id, e.g. claude-opus-5-5"
            onPicked: value => win.setModel(win.pickFor, value)
            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }

        // The + new tab's project defaults: Model or Permission mode, each
        // opening its menu where this one was.
        PickMenu {
            id: defaultsMenu

            // The link it hangs from, where the next menu hangs too.
            property Item from: null

            onPicked: value => {
                if (value === "model")
                    win.openProjectModelMenu(from);
                else
                    win.openProjectModeMenu(from);
            }
            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }

        PickMenu {
            id: modeMenu

            onPicked: value => win.setMode(win.pickFor, value, false)
            onClosed: {
                if (!bypassConfirm.open)
                    (win.reviewing ? review : reply).forceActiveFocus();
            }
        }

        PickMenu {
            id: issueMenu

            // "sort" or "label": what a pick changes.
            property string mode: "sort"

            onPicked: value => win.pickIssueMenu(value)
            onClosed: reply.forceActiveFocus()
        }

        PickMenu {
            id: designMenu

            other: ".strata/design/<name>.html"
            onPicked: value => win.openDesign(win.designFor, value)
            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }

        BypassConfirm {
            id: bypassConfirm

            onConfirmed: win.setMode(win.pickFor, "bypassPermissions", true)
            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }

        // Files dragged over the window: attached to the next prompt.
        DropArea {
            id: dropArea

            readonly property bool takes: !win.handedOff && !win.reviewing && !win.sending && (win.selectedId === "new" || !!win.agent)

            anchors.fill: parent
            keys: ["text/uri-list"]
            onEntered: drag => drag.accepted = takes && drag.hasUrls
            onDropped: event => {
                if (!takes || !event.hasUrls)
                    return;
                event.acceptProposedAction();
                win.attachFiles(event.urls);
                reply.forceActiveFocus();
            }
        }

        Rectangle {
            visible: dropArea.containsDrag && dropArea.takes
            anchors.fill: parent
            anchors.margins: Theme.spaceM
            radius: Theme.radiusCard
            color: Qt.alpha(Theme.accent, 0.06)
            border.width: Theme.hairline * 2
            border.color: Theme.accent

            Text {
                anchors.centerIn: parent
                width: parent.width - 2 * Theme.spaceL
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "Drop to attach · images go as images, text files as their contents, anything else as its path"
                color: Theme.accent
                font: Theme.label
            }
        }
    }
}
