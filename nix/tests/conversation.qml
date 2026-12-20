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
    }
}
