// The status strip (shell/agents/StatusStrip.qml); run by
// nix/tests/status-strip.nix. The agents are synthetic.
import QtQuick
import QtTest
import "../agents"
import ".."

Rectangle {
    width: 900
    height: 400
    color: Theme.background

    StatusStrip {
        id: s

        width: parent.width
    }

    SignalSpy { id: stops; target: s; signalName: "stop" }

    // The visible text, in tree order.
    function texts(item, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child instanceof Text && child.text !== "")
                out.push(child.text);
            texts(child, out);
        }
        return out;
    }

    function buttons(item, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child instanceof ChatButton)
                out.push(child);
            buttons(child, out);
        }
        return out;
    }

    function task(id, kind, type, status, extra) {
        return Object.assign({
            id: id,
            kind: kind,
            type: type,
            description: "Task " + id,
            status: status,
            startedAt: 1000,
            endedAt: status === "running" ? null : 53000,
            tools: null,
            lastTool: null
        }, extra ?? {});
    }

    function agent(state, live, extra) {
        return Object.assign({
            id: "claude-code:s",
            hosted: true,
            state: state,
            detail: null,
            live: live
        }, extra ?? {});
    }

    TestCase {
        name: "StatusStrip"
        when: windowShown

        function test_working_shows_the_tool_the_turn_and_a_stop_button() {
            const now = Date.now();
            s.agent = agent("running", {
                tool: "Bash: cargo test -p strata-core",
                turnStartedAt: now - 102000,
                turnEndedAt: null,
                tokens: 18400,
                costUsd: 0.214,
                tasks: []
            });
            s.now = now;
            const t = texts(s, []);
            compare(t[0], "Working");
            compare(t[1], "Bash: cargo test -p strata-core");
            compare(t[2], "turn 1m 42s · 18.4k tokens · $0.21");
            compare(t[3], "Stop turn · Esc");
            const b = buttons(s, []);
            compare(b.length, 1);
            b[0].clicked();
            compare(stops.count, 1);
        }

        function test_other_states_say_so_without_a_stop_button() {
            s.agent = agent("needs_permission", null, { detail: "Bash: rm -r x" });
            compare(texts(s, [])[0], "Waiting on you");
            compare(buttons(s, []).length, 1);
            s.agent = agent("done", {
                tool: null,
                turnStartedAt: 1000,
                turnEndedAt: 13000,
                tokens: 900,
                costUsd: 0.004,
                tasks: []
            }, { detail: "All tests pass.", awaitingReview: true });
            compare(texts(s, []), ["Done · review", "All tests pass.", "turn 12s · 900 tokens · <$0.01"]);
            compare(buttons(s, []).length, 0);
            s.agent = agent("failed", null, { detail: "API error 529" });
            compare(texts(s, []), ["Failed", "API error 529"]);
            s.agent = agent("idle", null);
            compare(texts(s, []), ["Idle"]);
            s.agent = { id: "claude-code:t", hosted: false, state: "running", live: null };
            compare(texts(s, []), ["Handed off", "continues in a terminal"]);
            compare(buttons(s, []).length, 0);
        }

        function test_one_line_per_task() {
            s.agent = agent("running", {
                tool: null,
                turnStartedAt: 1000,
                turnEndedAt: null,
                tokens: 0,
                costUsd: 0,
                tasks: [
                    task("a", "agent", "Explore", "running", { tools: 6 }),
                    task("b", "background", "Bash", "running"),
                    task("c", "agent", "Plan", "done"),
                    task("d", "background", null, "failed", { description: "" , lastTool: "Bash" })
                ]
            });
            s.now = 39000;
            const t = texts(s, []);
            compare(t.slice(3), [
                "sub-agent · Explore", "Task a", "0:38 · 6 tools",
                "background · Bash", "Task b", "0:38",
                "sub-agent · Plan", "Task c", "done 0:52",
                "background", "Bash", "failed 0:52"
            ]);
        }

        function test_many_tasks_collapse_to_a_count() {
            const tasks = [];
            for (let i = 0; i < 6; i++)
                tasks.push(task("t" + i, "agent", "Explore", i < 2 ? "running" : "done"));
            s.agent = agent("idle", { tool: null, turnStartedAt: null, turnEndedAt: null, tokens: 0, costUsd: 0, tasks: tasks });
            s.expanded = false;
            let t = texts(s, []);
            compare(t[t.length - 1], "▸ 6 sub-agents and tasks · 2 running");
            verify(t.indexOf("Task t0") < 0);
            s.expanded = true;
            t = texts(s, []);
            verify(t.indexOf("Task t5") >= 0);
            s.expanded = false;
        }
    }
}
