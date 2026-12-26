// An agent's conversation (shell/agents/Conversation.qml); run by
// nix/tests/conversation.nix. The items are synthetic, sent through a
// stubbed StrataState as strata-core's stream would send them.
import QtQuick
import QtTest
import "../agents"
import ".."

Item {
    id: top

    width: 700
    height: 600

    Conversation {
        id: conv

        anchors.fill: parent
        agentId: "a"
        pending: ({})
    }

    SignalSpy { id: approvals; target: conv; signalName: "approvePlan" }
    SignalSpy { id: keeps; target: conv; signalName: "keepPlanning" }
    SignalSpy { id: followUps; target: conv; signalName: "planFollowUpToggled" }

    TestCase {
        name: "Conversation"
        when: windowShown

        readonly property var list: conv.children.find(c => c.model !== undefined && c.atYEnd !== undefined)

        // A reply several paragraphs tall, so rows differ in height.
        function reply(id, n) {
            const blocks = [];
            for (let i = 0; i < n; i++)
                blocks.push({ type: "paragraph", markup: "Paragraph " + i + " of reply " + id + ", long enough to wrap onto a second line in a window this wide, or nearly." });
            return { id: id, at: 0, kind: "reply", text: "reply " + id, truncated: false, blocks: blocks };
        }

        function history(items) {
            StrataState.event("agent.messages.history", { agent: "a", items: items, omitted: 0 });
        }

        function push(item) {
            StrataState.event("agent.message", { agent: "a", item: item });
        }

        // Every item under `item` (depth first) for which `test` holds.
        function find(item, test) {
            const out = [];
            for (const c of item.children ?? []) {
                if (test(c))
                    out.push(c);
                out.push(...find(c, test));
            }
            return out;
        }

        function init() {
            const items = [];
            for (let i = 0; i < 60; i++)
                items.push(reply("r" + i, 1 + i % 4));
            items.push({ id: "t1", at: 0, kind: "toolCall", toolUseId: "u1", tool: "Bash", summary: "Bash: cargo test", input: { command: "cargo test" }, truncated: false, code: [] });
            items.push({ id: "t1r", at: 0, kind: "toolResult", toolUseId: "u1", output: "ok: 3 passed", isError: false, truncated: false });
            history(items);
            tryVerify(() => list.atYEnd, 2000, "a history is shown from its end");
            // Rows settle their heights over a few frames.
            wait(500);
        }

        // The view settles at the very end once rows have their heights,
        // margin included, and stays there as items come.
        function test_followsTheEnd() {
            verify(list.atYEnd);
            verify(conv.pinned);
            for (let i = 0; i < 5; i++)
                push(reply("live" + i, 3));
            tryVerify(() => list.atYEnd && list.count === 66, 2000);
        }

        // Scrolling up (the wheel) leaves the view where it is when items
        // come; scrolling back to the end follows again.
        function test_scrolledUpStays() {
            // Rows of one height, so the view's guesses at the rows it
            // has not built are right and the end stays put.
            const items = [];
            for (let i = 0; i < 120; i++)
                items.push({ id: "p" + i, at: 0, kind: "prompt", text: "prompt " + i, truncated: false });
            history(items);
            tryVerify(() => list.atYEnd, 2000);
            wait(300);
            for (let i = 0; i < 10; i++)
                mouseWheel(top, 300, 300, 0, 120);
            tryVerify(() => !list.moving && !conv.pinned, 3000, "the wheel unpins");
            // Well up: a wheel step here is only a few pixels.
            list.flick(0, 2500);
            tryVerify(() => !list.moving, 3000);
            verify(!conv.pinned);
            // The row at the middle stays about where it was (rows above
            // may still settle their heights by a few pixels), well short
            // of the end.
            const middle = () => list.indexAt(10, list.contentY + list.height / 2);
            const before = middle();
            push({ id: "late", at: 0, kind: "prompt", text: "late", truncated: false });
            wait(200);
            verify(Math.abs(middle() - before) <= 1);
            verify(!list.atYEnd);
            verify(!conv.pinned);
            tryVerify(() => {
                list.flick(0, -5000);
                return conv.pinned && list.atYEnd;
            }, 5000, "back at the end, it follows again");
            push({ id: "later", at: 0, kind: "prompt", text: "later", truncated: false });
            tryVerify(() => list.atYEnd && !list.moving, 2000);
        }

        // Opening a call at the end leaves its line where it was clicked,
        // and the view, now short of the end, stops following so the call
        // can be read: its result, a resize or a new item leave the line
        // where it is. Back at the end, the view follows again.
        function test_openingACallKeepsItsLine() {
            const items = [];
            for (let i = 0; i < 40; i++)
                items.push({ id: "p" + i, at: 0, kind: "prompt", text: "prompt " + i, truncated: false });
            // Still running: no result yet.
            items.push({ id: "big", at: 0, kind: "toolCall", toolUseId: "ubig", tool: "Bash", summary: "Bash: long", input: { command: "long" }, truncated: false, code: [] });
            for (let i = 0; i < 3; i++)
                items.push({ id: "q" + i, at: 0, kind: "prompt", text: "after " + i, truncated: false });
            history(items);
            tryVerify(() => list.atYEnd, 2000);
            wait(500);
            const summary = find(list.contentItem, c => c.text === "Bash: long")[0];
            const lineY = () => Math.round(summary.mapToItem(top, 0, 0).y);
            const y = lineY();
            conv.toggle("big");
            wait(500);
            compare(lineY(), y);
            verify(!list.atYEnd);
            verify(!conv.pinned);

            const lines = [];
            for (let i = 0; i < 200; i++)
                lines.push("line " + i);
            push({ id: "bigr", at: 0, kind: "toolResult", toolUseId: "ubig", output: lines.join("\n"), isError: false, truncated: false });
            wait(300);
            compare(lineY(), y, "its result does not move it");
            top.height = 500;
            wait(300);
            compare(lineY(), y, "a resize does not move it");
            push({ id: "next", at: 0, kind: "prompt", text: "next", truncated: false });
            wait(300);
            compare(lineY(), y, "a new item does not move it");
            top.height = 600;

            tryVerify(() => {
                list.flick(0, -5000);
                return conv.pinned && list.atYEnd;
            }, 5000, "back at the end, it follows again");
            push({ id: "later", at: 0, kind: "prompt", text: "later", truncated: false });
            tryVerify(() => list.atYEnd && !list.moving, 2000);
        }

        // Opening the last call stops the follow; folding it again, back
        // at the end, follows on.
        function test_foldingAtTheEndFollows() {
            verify(list.atYEnd);
            conv.toggle("t1");
            wait(500);
            verify(!conv.pinned);
            conv.toggle("t1");
            tryVerify(() => list.atYEnd, 2000);
            wait(400);
            verify(conv.pinned);
            push(reply("after", 2));
            tryVerify(() => list.atYEnd, 2000);
        }

        // Narrower (text wraps, rows grow) or shorter, a view that follows
        // stays at the end, and goes on following.
        function test_resizeKeepsTheEnd() {
            verify(list.atYEnd);
            top.width = 450;
            wait(500);
            verify(list.atYEnd);
            verify(conv.pinned);
            top.height = 400;
            wait(300);
            verify(list.atYEnd);
            push(reply("after", 2));
            tryVerify(() => list.atYEnd, 2000);
            top.width = 700;
            top.height = 600;
            wait(300);
            verify(list.atYEnd);
        }

        // A resync asks a shown conversation for its history again at
        // once, and one not shown only once it is.
        function test_resyncWaitsUntilActive() {
            StrataState.calls = [];
            conv.active = false;
            StrataState.resynced();
            compare(StrataState.calls.length, 0);
            verify(conv.stale);
            conv.active = true;
            compare(StrataState.calls.length, 1);
            compare(StrataState.calls[0].method, "agent.messages.subscribe");
            compare(StrataState.calls[0].params.id, "a");
            verify(!conv.stale);
            // The fresh history replaces what was shown.
            history([{ id: "fresh", at: 0, kind: "prompt", text: "fresh", truncated: false }]);
            compare(list.count, 1);
            compare(conv.items["fresh"].text, "fresh");
            compare(conv.items["r0"], undefined);
            StrataState.resynced();
            compare(StrataState.calls.length, 2);
        }

        // A folded tool call builds no detail; opening it does. Its copy
        // button has the line, the input and the output.
        function test_toolDetailOnlyWhenOpen() {
            const details = () => find(list.contentItem, c => c.inputText !== undefined && c.outputSpans !== undefined);
            compare(details().length, 0);
            conv.toggle("t1");
            tryVerify(() => details().length === 1 && details()[0].output === "ok: 3 passed");
            compare(details()[0].input.command, "cargo test");
            conv.toggle("t1");
            tryVerify(() => details().length === 0);

            // The line's text, in its Row, in the line that has the button.
            const summary = find(list.contentItem, c => c.text === "Bash: cargo test")[0];
            const line = summary.parent.parent;
            const copy = line.children.find(c => c.payload !== undefined);
            compare(copy.payload, "");
            const at = line.mapToItem(top, 10, line.height / 2);
            mouseMove(top, at.x, at.y);
            tryVerify(() => copy.enabled);
            compare(copy.payload, "Bash: cargo test\n\n{\n  \"command\": \"cargo test\"\n}\n\nok: 3 passed");
        }

        // A prompt's attachments are chips with names and sizes, never an
        // image; one of attachments alone has no bubble.
        function test_attachmentsAreChips() {
            push({ id: "pa", at: 0, kind: "prompt", text: "Why is this cut off?", truncated: false,
                   attachments: [{ name: "Shot 1.png", kind: "image", bytes: 1843211 }, { name: "build.log", kind: "text", bytes: 20 }] });
            push({ id: "pb", at: 0, kind: "prompt", text: "", truncated: false,
                   attachments: [{ name: "only.png", kind: "image", bytes: 3, scaled: true }] });
            const has = text => find(list.contentItem, c => c.text === text && c.visible).length > 0;
            tryVerify(() => has("Shot 1.png") && has("1.8 MiB") && has("build.log") && has("only.png"));
            // No × and no "contents": these were sent.
            verify(!has("20 B · contents"));
            // A scaled-down image says so (#267).
            verify(has("3 B · scaled"));
            compare(find(list.contentItem, c => c instanceof Image && c.visible).length, 0);
            const bubbles = find(list.contentItem, c => c.notes !== undefined && c.hasText !== undefined);
            const withText = bubbles.find(b => b.parent.attached.length === 2);
            verify(withText && withText.visible);
            const only = bubbles.find(b => b.parent.attached.length === 1 && b.parent.attached[0].name === "only.png");
            verify(only && !only.visible);
            verify(only.parent.height > 0);
        }

        // strata's notes on intake's cards are lines under the prompt, not
        // its text; a filed issue's offers a session through the window,
        // and a note sent alone has no bubble.
        function test_receiptsAreLines() {
            const filed = { status: "filed", ok: true, text: "Filed #352 \"Rows\"", url: "https://github.com/o/r/issues/352", number: 352, repo: "o/r", created: true };
            const declined = { status: "declined", ok: true, text: "Declined: editing issue #9", created: false };
            const failed = { status: "closed", ok: false, text: "Commented on #41, but did not close it", url: "https://github.com/o/r/issues/41", number: 41, repo: "o/r", created: false };
            const visible = name => find(list.contentItem, c => c.objectName === name && c.visible);
            push({ id: "pr1", at: 0, kind: "prompt", text: "next, the footer", truncated: false, receipts: [filed, failed] });
            tryVerify(() => visible("receiptLine").length === 2);
            compare(visible("receiptLine").map(l => l.text), ["✓ Filed #352 \"Rows\"", "✕ Commented on #41, but did not close it"]);
            for (const l of visible("receiptLine"))
                compare(l.textFormat, Text.PlainText);
            // The note is not the user's words.
            compare(find(list.contentItem, c => c.visible && typeof c.content === "string" && c.content.indexOf("Filed") >= 0).length, 0);
            // Only the filed issue's line offers a session, in one click
            // while its prompt is the newest.
            const starts = visible("receiptStart");
            compare(starts.length, 1);
            compare(visible("receiptEdit").map(e => e.text), ["edit first…"]);
            const started = [];
            conv.receiptStartSession.connect((n, repo) => started.push(n + " " + repo));
            starts[0].clicked();
            compare(started, ["352 o/r"]);
            // Edit first… says the line is the newest prompt's: a session
            // from it ends the intake conversation (the window's).
            const edits = [];
            conv.receiptEditSession.connect((n, repo, fresh) => edits.push(n + " " + repo + " " + fresh));
            visible("receiptEdit")[0].clicked();
            compare(edits, ["352 o/r true"]);
            // A session open for it: go to session instead.
            conv.issueSession = n => n === 352 ? "claude-code:x" : "";
            tryVerify(() => visible("receiptGoTo").length === 1);
            compare(visible("receiptStart").length, 0);
            conv.issueSession = n => "";
            // A newer prompt (the decline, sent alone): the older line
            // shows the issue's card first, and the decline has no bubble.
            push({ id: "pr2", at: 0, kind: "prompt", text: "", truncated: false, receipts: [declined] });
            tryVerify(() => visible("receiptLine").length === 3);
            compare(visible("receiptLine")[2].text, "Declined: editing issue #9");
            compare(visible("receiptStart").length, 0);
            compare(visible("receiptEdit").map(e => e.text), ["start session…"]);
            visible("receiptEdit")[0].clicked();
            compare(edits, ["352 o/r true", "352 o/r false"]);
            const bubbles = find(list.contentItem, c => c.notes !== undefined && c.hasText !== undefined);
            const alone = bubbles.find(b => b.parent.receipts.length === 1 && b.parent.receipts[0].status === "declined");
            verify(alone && !alone.visible);
            verify(alone.parent.height > 0);
        }

        // A session's proposal the user started: a green line that goes to
        // the new session while it is open in the window.
        function test_aStartedProposalGoesToItsSession() {
            const started = { status: "proposal_started", ok: true, text: "Started \"Volume\" on \"sound-volume\"", agent: "claude-code:child", created: false };
            const visible = name => find(list.contentItem, c => c.objectName === name && c.visible);
            push({ id: "ps1", at: 0, kind: "prompt", text: "now #423", truncated: false, receipts: [started] });
            tryVerify(() => visible("receiptLine").some(l => l.text === "✓ Started \"Volume\" on \"sound-volume\""));
            compare(visible("receiptGoTo").length, 0);
            compare(visible("receiptStart").length, 0);
            const opened = [];
            conv.receiptOpenSession.connect(agent => opened.push(agent));
            conv.liveSession = id => id === "claude-code:child" ? id : "";
            tryVerify(() => visible("receiptGoTo").length === 1);
            visible("receiptGoTo")[0].clicked();
            compare(opened, ["claude-code:child"]);
            conv.liveSession = id => "";
        }

        // Session references strata told the agent about are drawn in the
        // accent and go to their session on Ctrl+click; a reference it
        // did not resolve, and a bare @branch, stay text.
        function test_sessionReferencesLink() {
            const text = "tell @session:lock-footer. Not @session:nope or @lock-footer, see (@session:old)";
            push({ id: "sr1", at: 0, kind: "prompt", text: text, truncated: false, sessionRefs: [
                { branch: "lock-footer", agent: "claude-code:lf", title: "Lock footer", state: "running" },
                { branch: "old", agent: "claude-code:old", title: "Old one", state: "ended" }
            ] });
            const texts = () => find(list.contentItem, c => c.refActivated !== undefined && c.visible && c.content === text);
            tryVerify(() => texts().length === 1);
            const t = texts()[0];
            compare(t.refs.map(r => [text.slice(r.start, r.end), r.agent]),
                    [["@session:lock-footer", "claude-code:lf"], ["@session:old", "claude-code:old"]]);
            // Runs cover the text, the references as `session`.
            compare(t.runs.reduce((n, r) => n + r[0], 0), text.length);
            compare(t.runs.filter(r => r[1] === "session").length, 2);
            verify(t.textFormat === TextEdit.RichText);
            compare(t.getText(0, t.length), text);

            const opened = [];
            const open = (agent, live) => opened.push(agent + " " + live);
            conv.openSessionRef.connect(open);
            conv.sessionInfo = id => id === "claude-code:lf" ? { title: "Lock footer: clock", state: "waiting_input", review: false } : null;
            t.refActivated(t.refs[0]);
            t.refActivated(t.refs[1]);
            compare(opened, ["claude-code:lf true", "claude-code:old false"]);
            compare(conv.refTip(t.refs[0]), "Lock footer: clock · needs you · Ctrl+click go to session");
            compare(conv.refTip(t.refs[1]), "Old one · ended · Ctrl+click closed sessions");
            conv.openSessionRef.disconnect(open);
            conv.sessionInfo = id => null;

            // Without sessionRefs nothing is a reference.
            push({ id: "sr2", at: 0, kind: "prompt", text: "plain @session:lock-footer", truncated: false });
            const plain = () => find(list.contentItem, c => c.refActivated !== undefined && c.visible && c.content === "plain @session:lock-footer");
            tryVerify(() => plain().length === 1);
            compare(plain()[0].refs, []);
            compare(plain()[0].runs, null);
        }

        // A prompt with blocks is drawn as markdown: its code coloured,
        // its references in the accent and acting as in a plain prompt
        // (but not in inline code), its bubble as wide as it needs.
        function test_aPromptIsMarkdown() {
            const text = "ask @session:lock-footer, not `@session:old`\n\n```rust\nfn x() {}\n```";
            push({ id: "md1", at: 0, kind: "prompt", text: text, truncated: false,
                   blocks: [
                       { type: "paragraph", markup: "ask @session:lock-footer, not <code>@session:old</code>" },
                       { type: "code", lang: "rust", text: "fn x() {}", spans: [[2, "keyword"], [1, ""], [1, "function"], [5, ""]] }
                   ],
                   sessionRefs: [
                       { branch: "lock-footer", agent: "claude-code:lf", title: "Lock footer", state: "running" },
                       { branch: "old", agent: "claude-code:old", title: "Old one", state: "ended" }
                   ] });
            const mds = () => find(list.contentItem, c => c.objectName === "promptMarkdown" && c.visible && c.blocks.length === 2);
            tryVerify(() => mds().length === 1);
            const md = mds()[0];
            // The plain text is not drawn beside it.
            compare(find(list.contentItem, c => c.refActivated !== undefined && c.visible && c.content === text).length, 0);
            const paras = find(md, c => c.refActivated !== undefined && c.content !== undefined && c.rich === true);
            compare(paras.length, 1);
            const p = paras[0];
            compare(p.refs.map(r => [p.getText(r.start, r.end), r.agent]), [["@session:lock-footer", "claude-code:lf"]]);
            verify(p.content.indexOf("<font color=\"" + Theme.accent + "\">@session:lock-footer</font>") >= 0, p.content);
            compare(p.getText(0, p.length), "ask @session:lock-footer, not @session:old");
            const opened = [];
            const open = (agent, live) => opened.push(agent);
            conv.openSessionRef.connect(open);
            p.refActivated(p.refs[0]);
            compare(opened, ["claude-code:lf"]);
            conv.openSessionRef.disconnect(open);
            // The code block, coloured.
            const code = find(md, c => c.content === "fn x() {}");
            compare(code.length, 1);
            verify(code[0].runMarkup.indexOf(Theme.syntaxKeyword) >= 0);
            // A code block takes the bubble's width.
            compare(md.naturalWidth, md.width);

            // A one-line prompt stays snug.
            push({ id: "md2", at: 0, kind: "prompt", text: "short **one**", truncated: false,
                   blocks: [{ type: "paragraph", markup: "short <b>one</b>" }] });
            const short = () => find(list.contentItem, c => c.objectName === "promptMarkdown" && c.visible && c.blocks.length === 1 && c.blocks[0].markup === "short <b>one</b>");
            tryVerify(() => short().length === 1 && short()[0].naturalWidth > 0);
            verify(short()[0].naturalWidth < short()[0].width / 2, short()[0].naturalWidth + " of " + short()[0].width);
            compare(find(list.contentItem, c => c.objectName === "promptCut" && c.visible).length, 0);

            // A cut one says so.
            push({ id: "md3", at: 0, kind: "prompt", text: "cut", truncated: true,
                   blocks: [{ type: "paragraph", markup: "cut" }] });
            tryVerify(() => find(list.contentItem, c => c.objectName === "promptCut" && c.visible).length === 1);
        }

        // An approval (#386) shows a green line over its text, the
        // marker never.
        function test_anApprovalIsMarked() {
            push({ id: "ap", at: 0, kind: "prompt", text: "The design is approved.", truncated: false,
                   designApproved: { design: 36, title: "Settings", file: ".strata/design/settings.html", rev: 3 } });
            push({ id: "pl", at: 0, kind: "prompt", text: "plain", truncated: false });
            const lines = () => find(list.contentItem, c => c.objectName === "approvedLine");
            tryVerify(() => lines().some(l => l.visible));
            const shown = lines().filter(l => l.visible);
            compare(shown.length, 1);
            compare(shown[0].text, "◧ approved settings.html · rev 3");
            compare(shown[0].textFormat, Text.PlainText);
        }

        // Messages between sessions: a card for one that came in, ✉ on a
        // send, and a held message's card, which Deliver asks strata-core
        // to deliver and its release folds to one line.
        function test_messagesBetweenSessions() {
            const para = text => [{ type: "paragraph", markup: text }];
            push({ id: "p1", at: 0, kind: "peerMessage", from: "api-worker", address: "uds:/run/x.sock", text: "Migration landed.\nRebase.", truncated: false, blocks: para("Migration landed."), midTurn: false });
            push({ id: "s1", at: 0, kind: "toolCall", toolUseId: "u9", tool: "SendMessage", summary: "→ api-worker · Thanks", input: { to: "api-worker", message: "Thanks" }, truncated: false, messageBlocks: para("Thanks") });
            push({ id: "n1", at: 0, kind: "notice", text: "↩ Review PR finished · LGTM. …", status: "handback", detail: "LGTM.\n\nNo findings.", blocks: para("LGTM."), truncated: false });
            push({ id: "held:m1", at: 0, kind: "peerHeld", held: { key: "m1", from: "api-worker", cause: "mode-mismatch", expires: true, canDeliver: true, heldAt: 0 } });
            tryVerify(() => list.count === 65);
            const has = text => find(list.contentItem, c => c.text === text && c.visible).length > 0;
            tryVerify(() => has("api-worker") && has("Migration landed. …"), 2000, "the card shows its sender and first line");
            verify(has("started a turn · " + Qt.formatTime(new Date(0), Theme.clockFormat)));
            verify(has("✉"));
            verify(has("✉ Message from api-worker is held"));

            // Opened: the whole message, and the address a reply goes to.
            conv.toggle("p1");
            tryVerify(() => has("uds:/run/x.sock"));
            // A send unfolds to its message.
            conv.toggle("s1");
            tryVerify(() => find(list.contentItem, c => c.messageBlocks !== undefined && c.hasMessage === true).length === 1);
            // A report unfolds to markdown.
            conv.toggle("n1");
            tryVerify(() => find(list.contentItem, c => c.blocks !== undefined && c.text === "LGTM.\n\nNo findings.").length === 1);

            StrataState.calls = [];
            const deliver = find(list.contentItem, c => c.label === "Deliver" && c.visible)[0];
            verify(deliver);
            conv.deliver("m1");
            compare(StrataState.calls[0].method, "agent.held.deliver");
            compare(StrataState.calls[0].params.key, "m1");
            push({ id: "held:m1:closed", at: 0, kind: "peerHeldClosed", key: "m1", from: "api-worker", outcome: "delivered" });
            tryVerify(() => has("✉ Message from api-worker delivered."));
            verify(!has("✉ Message from api-worker is held"));
            compare(list.count, 65);
            // One held before the history began is a line of its own.
            push({ id: "held:m2:closed", at: 0, kind: "peerHeldClosed", key: "m2", from: "x", outcome: "expired" });
            tryVerify(() => has("✗ Message from x expired before it was delivered."));
            // One from the project's intake, sent on the user's Send (#375),
            // says so beside its sender; another session's does not.
            verify(!has("via intake · sent on your approval"));
            push({ id: "p2", at: 0, kind: "peerMessage", from: "strata intake", address: "uds:/run/i.sock", text: "The API changed.", truncated: false, blocks: para("The API changed."), midTurn: true, viaIntake: true });
            tryVerify(() => has("via intake · sent on your approval") && has("strata intake"));
        }

        // A plan made in design mode is its design's card: Approve says how
        // many notes go with it, Keep designing, and a chip per follow-up.
        function test_aDesignsPlanCard() {
            const request = { id: 7, kind: "plan", tool: "ExitPlanMode", ownDesign: true, target: ".strata/design/pane.html", summary: "Plan", input: {} };
            conv.pending = { "7": request };
            conv.planShown = true;
            conv.planNotes = 2;
            conv.planFollowUps = { pullRequest: true, codeReview: false, custom: false };
            push({ id: "q7", at: 0, kind: "request", request: request });
            const has = text => find(list.contentItem, c => c.text === text && c.visible).length > 0;
            tryVerify(() => has("Design ready for approval"));
            verify(has("◧ pane.html · shown in the design window"));
            verify(has("then:"));
            const button = label => find(list.contentItem, c => c.label === label && c.visible)[0];
            verify(button("Keep designing"));
            verify(!button("Show design"));
            verify(!button("Plan as text"));
            const pr = find(list.contentItem, c => c.objectName === "pullRequestChip")[0];
            const review = find(list.contentItem, c => c.objectName === "codeReviewChip")[0];
            verify(!find(pr, c => c instanceof Text)[0].font.strikeout);
            verify(find(review, c => c instanceof Text)[0].font.strikeout);
            mouseClick(review);
            compare(followUps.count, 1);
            compare(followUps.signalArguments[0][0], "codeReview");
            mouseClick(button("Approve with 2 notes"));
            compare(approvals.count, 1);
            compare(approvals.signalArguments[0][0], 7);
            mouseClick(button("Keep designing"));
            compare(keeps.count, 1);
            // Without notes, and with the config's own message (no chips).
            conv.planNotes = 0;
            conv.planFollowUps = { pullRequest: false, codeReview: false, custom: true };
            tryVerify(() => !!button("Approve design"));
            verify(!has("then:"));
            conv.pending = ({});
            conv.planShown = false;
            conv.planFollowUps = null;
        }

        // A compaction's summary is one quiet line, opened to its markdown,
        // and says when it was cut short.
        function test_compactionSummaryFolds() {
            const summary = "Summary:\n1. Fix the tests.";
            push({ id: "k1", at: 0, kind: "notice", text: "Conversation compacted", status: "compacted", detail: summary, blocks: [{ type: "paragraph", markup: "Summary:" }], truncated: true });
            const has = text => find(list.contentItem, c => c.text === text && c.visible).length > 0;
            const drawn = () => find(list.contentItem, c => c.blocks !== undefined && c.text === summary && c.visible).length;
            tryVerify(() => has("Conversation compacted"), 2000, "the summary folds to one line");
            compare(drawn(), 0);
            verify(!has("Cut short."));
            conv.toggle("k1");
            tryVerify(() => drawn() === 1, 2000, "opened, the summary is markdown");
            verify(has("Cut short."));
        }

        // `n` lines of a pasted log.
        function log(n) {
            const lines = [];
            for (let i = 0; i < n; i++)
                lines.push("error[E" + i + "]: something failed at line " + i);
            return lines.join("\n");
        }

        // The code blocks (their SelectableText) whose text is `text`.
        function codeEdits(text) {
            return find(list.contentItem, c => c.runs !== undefined && c.content === text && c.visible);
        }

        // The code block's box: the edit's clipper's parent.
        function codeBox(edit) {
            return edit.parent.parent;
        }

        // A long code block folds to its first lines, says how many it
        // hides, and opens and folds again; its text stays whole. It
        // stays as it was when its row is made again, and a short block
        // is drawn as before.
        function test_aLongCodeBlockFolds() {
            const text = log(240);
            push({ id: "lc", at: 0, kind: "prompt", text: "see:\n\n```\n" + text + "\n```", truncated: false,
                   blocks: [{ type: "paragraph", markup: "see:" }, { type: "code", lang: "", text: text }] });
            push({ id: "sc", at: 0, kind: "prompt", text: "```\nshort\n```", truncated: false,
                   blocks: [{ type: "code", lang: "", text: "short\nblock" }] });
            tryVerify(() => codeEdits(text).length === 1 && codeEdits("short\nblock").length === 1, 2000);
            tryVerify(() => list.atYEnd, 2000);
            const edit = codeEdits(text)[0];
            const box = codeBox(edit);
            const fold = () => find(box, c => c.objectName === "codeFold")[0];
            verify(fold().visible);
            compare(fold().text, "Show 228 more lines");
            compare(edit.lineCount, 240);
            verify(box.height < edit.implicitHeight / 10, box.height + " of " + edit.implicitHeight);
            // Folded, the text is all there, for selecting and copying.
            compare(edit.getText(0, edit.length).replace(/\u2028/g, "\n"), text);
            // The message itself does not fold: its code is folded.
            const prompt = find(list.contentItem, c => c.objectName === "promptMarkdown" && c.visible && c.blocks.length === 2 && c.blocks[1].text === text)[0];
            compare(find(prompt.parent.parent, c => c.objectName === "promptFold" && c.visible).length, 0);

            // A short block has no fold, and is as tall as its text.
            const short = codeEdits("short\nblock")[0];
            compare(find(codeBox(short), c => c.objectName === "codeFold" && c.visible).length, 0);
            compare(codeBox(short).height, short.implicitHeight + 2 * Theme.spaceS);

            // Opened, it is whole, the fold stays where it was clicked and
            // the view stops following; the message still does not fold.
            const y = Math.round(edit.mapToItem(top, 0, 0).y);
            mouseClick(fold());
            tryVerify(() => fold().text === "Show less", 2000);
            wait(400);
            compare(Math.round(edit.mapToItem(top, 0, 0).y), y);
            compare(box.height, edit.implicitHeight + fold().height + Theme.spaceXs + 2 * Theme.spaceS);
            verify(!conv.pinned);
            verify(conv.expanded["lc:code:1"]);
            compare(find(prompt.parent.parent, c => c.objectName === "promptFold" && c.visible).length, 0);

            // Made again, it is still open.
            list.positionViewAtBeginning();
            tryVerify(() => codeEdits(text).length === 0, 2000, "its row is let go");
            list.positionViewAtEnd();
            tryVerify(() => codeEdits(text).length === 1, 2000);
            tryVerify(() => find(codeBox(codeEdits(text)[0]), c => c.objectName === "codeFold")[0].text === "Show less", 2000);
            conv.toggle("lc:code:1");
            tryVerify(() => find(codeBox(codeEdits(text)[0]), c => c.objectName === "codeFold")[0].text === "Show 228 more lines", 2000);
        }

        // A reply's long code block folds too.
        function test_aReplysLongCodeBlockFolds() {
            const text = log(30);
            push({ id: "rc", at: 0, kind: "reply", text: "```\n" + text + "\n```", truncated: false,
                   blocks: [{ type: "code", lang: "", text: text }] });
            tryVerify(() => codeEdits(text).length === 1, 2000);
            const fold = find(codeBox(codeEdits(text)[0]), c => c.objectName === "codeFold")[0];
            verify(fold.visible);
            compare(fold.text, "Show 18 more lines");
            tryVerify(() => list.atYEnd, 2000, "a folded block at the end is followed");
        }

        // A long prompt without code (pasted text) folds as a whole, its
        // text all there; it opens and folds again, and a short one does
        // not fold.
        function test_aLongPromptFolds() {
            const text = log(60);
            push({ id: "lp", at: 0, kind: "prompt", text: text, truncated: false });
            push({ id: "sp", at: 0, kind: "prompt", text: "a short one", truncated: false });
            const body = () => find(list.contentItem, c => c.objectName === "promptBody" && c.visible && c.children.some(t => t.content === text))[0];
            tryVerify(() => body() !== undefined, 2000);
            tryVerify(() => list.atYEnd, 2000);
            const edit = body().children.find(t => t.content === text);
            const fold = () => find(body().parent, c => c.objectName === "promptFold")[0];
            verify(fold().visible);
            verify(/^Show \d+ more lines$/.test(fold().text), fold().text);
            verify(body().height < edit.implicitHeight / 3, body().height + " of " + edit.implicitHeight);
            verify(body().clip);
            compare(edit.getText(0, edit.length), text);
            const shortBody = find(list.contentItem, c => c.objectName === "promptBody" && c.visible && c.children.some(t => t.content === "a short one"))[0];
            compare(find(shortBody.parent, c => c.objectName === "promptFold" && c.visible).length, 0);

            mouseClick(fold());
            tryVerify(() => fold().text === "Show less", 2000);
            compare(body().height, edit.implicitHeight);
            verify(!body().clip);
            conv.toggle("lp:all");
            tryVerify(() => fold().text !== "Show less", 2000);
        }
    }
}
