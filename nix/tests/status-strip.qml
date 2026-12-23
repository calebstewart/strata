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

    PickMenu {
        id: menu

        items: [
            { value: "default", label: "Ask" },
            { value: "plan", label: "Plan", about: "Reads and plans." }
        ]
        other: "A full model id"
    }

    BypassConfirm {
        id: bypass
    }

    // The tab menu's "Open design…": the field alone.
    PickMenu {
        id: pathMenu

        other: ".strata/design/<name>.html"
        otherText: ".strata/design/"
        heading: "Open a design for Fix the bug: an .html file in its worktree."
    }

    SignalSpy { id: picks; target: menu; signalName: "picked" }
    SignalSpy { id: confirms; target: bypass; signalName: "confirmed" }
    SignalSpy { id: stops; target: s; signalName: "stop" }
    SignalSpy { id: modelClicks; target: s; signalName: "modelClicked" }
    SignalSpy { id: modeClicks; target: s; signalName: "modeClicked" }
    SignalSpy { id: designClicks; target: s; signalName: "designClicked" }
    SignalSpy { id: resumes; target: s; signalName: "resumeAtReset" }
    SignalSpy { id: paths; target: pathMenu; signalName: "picked" }

    function modelModes(item, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child instanceof ModelMode)
                out.push(child);
            modelModes(child, out);
        }
        return out;
    }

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

    function spinners(item, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child instanceof Spinner)
                out.push(child);
            spinners(child, out);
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
            compare(t.slice(2, 4), ["Default model", "Ask"]);
            compare(t[4], "turn 1m 42s · 18.4k tokens · $0.21");
            compare(t[5], "Stop turn · Esc");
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
            compare(texts(s, []), ["Done · review", "All tests pass.", "Default model", "Ask", "turn 12s · 900 tokens · <$0.01"]);
            compare(buttons(s, []).length, 0);
            s.agent = agent("failed", null, { detail: "API error 529" });
            compare(texts(s, []), ["Failed", "API error 529", "Default model", "Ask"]);
            s.agent = agent("idle", null);
            compare(texts(s, []), ["Idle", "Default model", "Ask"]);
            s.agent = { id: "claude-code:t", hosted: false, state: "running", live: null };
            compare(texts(s, []), ["Handed off", "continues in a terminal"]);
            compare(buttons(s, []).length, 0);
        }

        function test_a_limited_turn_offers_to_resume_at_the_reset() {
            const now = new Date(2026, 11, 22, 12, 0).getTime();
            const resets = now + 48 * 60000;
            const at = ms => Qt.formatTime(new Date(ms), Theme.clockFormat);
            // A new agent restarts the clock at Date.now(): pin it after.
            s.agent = agent("failed", null, { detail: "5-hour limit reached", limit: { type: "five_hour", resetsAt: resets }, resumeAt: null });
            s.now = now;
            compare(texts(s, []), ["Limited", "5-hour limit · resets " + at(resets), "Default model", "Ask", "Resume at " + at(resets + 60000)]);
            compare(s.stateColor(), Theme.error);
            let b = buttons(s, []);
            compare(b.length, 1);
            b[0].clicked();
            compare(resumes.count, 1);
            compare(resumes.signalArguments[0][0], true);
            // Set: when, and Cancel.
            s.agent = agent("failed", null, { limit: { type: "five_hour", resetsAt: resets }, resumeAt: resets + 60000 });
            s.now = now;
            compare(texts(s, []), ["Resumes " + at(resets + 60000), "5-hour limit · in 49m", "Default model", "Ask", "Cancel"]);
            compare(s.stateColor(), Theme.warn);
            buttons(s, [])[0].clicked();
            compare(resumes.signalArguments[1][0], false);
            // With no reset time, or in a terminal, there is nothing to resume at.
            s.agent = agent("failed", null, { limit: { type: null, resetsAt: null } });
            compare(texts(s, []), ["Limited", "Usage limit · reset time unknown", "Default model", "Ask"]);
            s.agent = { id: "claude-code:t", hosted: false, state: "failed", live: null, limit: { type: "seven_day", resetsAt: resets } };
            compare(texts(s, [])[0], "Limited");
            compare(buttons(s, []).length, 0);
            // Moved on: the limit is gone with the failure.
            s.agent = agent("idle", null, { limit: { type: "five_hour", resetsAt: resets } });
            compare(texts(s, [])[0], "Idle");
        }

        // A reset on another day names the day: 21:00 on Tue 22 Dec, and
        // the 5-hour reset at 02:00 on Wed 23 Dec. Local times on both sides,
        // so the runner's timezone does not move the day.
        function test_a_reset_on_another_day_names_the_day() {
            const now = new Date(2026, 11, 22, 21, 0).getTime();
            const resets = new Date(2026, 11, 23, 2, 0).getTime();
            s.agent = agent("failed", null, { limit: { type: "five_hour", resetsAt: resets }, resumeAt: null });
            s.now = now;
            const day = Qt.formatDate(new Date(resets), Theme.weekdayFormat);
            verify(day !== "" && day !== Qt.formatDate(new Date(now), Theme.weekdayFormat));
            const at = ms => Qt.formatTime(new Date(ms), Theme.clockFormat);
            compare(texts(s, [])[1], "5-hour limit · resets " + day + " " + at(resets));
            compare(texts(s, [])[4], "Resume at " + day + " " + at(resets + 60000));
            // The same reset seen from 01:00 that day is today: no day name.
            s.now = new Date(2026, 11, 23, 1, 0).getTime();
            compare(texts(s, [])[1], "5-hour limit · resets " + at(resets));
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
            compare(t.slice(5), [
                "sub-agent · Explore", "Task a", "0:38 · 6 tools",
                "background · Bash", "Task b", "0:38",
                "sub-agent · Plan", "Task c", "done 0:52",
                "background", "Bash", "failed 0:52"
            ]);
        }

        function test_task_lines_outlive_live_updates() {
            failOnWarning(/.*/);
            const live = tasks => ({ tool: "Bash", turnStartedAt: 1000, turnEndedAt: null, tokens: 0, costUsd: 0, tasks: tasks });
            s.agent = agent("running", live([task("a", "agent", "Explore", "running"), task("b", "background", "Bash", "running")]));
            // The strip's own spinner, then one per running task.
            const before = spinners(s, []);
            compare(before.length, 3);
            // The agents part again: the tasks' tools move on, the turn's
            // tool too. The same spinners keep turning.
            s.agent = agent("running", Object.assign(live([
                task("a", "agent", "Explore", "running", { tools: 3, lastTool: "Grep" }),
                task("b", "background", "Bash", "running")
            ]), { tool: "Read" }));
            compare(spinners(s, []), before);
            // A task ends: its spinner gives way to a dot, the other stays.
            s.agent = agent("running", live([
                task("a", "agent", "Explore", "done", { tools: 3 }),
                task("b", "background", "Bash", "running")
            ]));
            compare(spinners(s, []), [before[0], before[2]]);
            verify(texts(s, []).indexOf("done 0:52 · 3 tools") >= 0);
        }

        function test_the_model_and_mode_show_and_open_their_menus() {
            s.agent = agent("done", null, { model: "claude-opus-5-5", permissionMode: "acceptEdits" });
            let t = texts(s, []);
            compare(t.slice(1, 3), ["Opus 5.5", "Accept edits"]);
            const chips = modelModes(s, []);
            compare(chips.length, 1);
            const mm = chips[0];
            compare(mm.modelLabel("claude-sonnet-4-5-20250929"), "Sonnet 4.5");
            compare(mm.modelLabel("opus[1m]"), "Opus (1M)");
            compare(mm.modelLabel("opusplan"), "Opus plan");
            compare(mm.modelLabel(null), "Default model");
            compare(mm.modelLabel("us.anthropic.claude-x:0"), "us.anthropic.claude-x:0");
            // Shift+Tab's cycle never reaches Auto, Don't ask or Bypass.
            compare(mm.nextMode(null), "acceptEdits");
            compare(mm.nextMode("acceptEdits"), "plan");
            compare(mm.nextMode("plan"), "default");
            compare(mm.nextMode("bypassPermissions"), "default");
            compare(mm.nextMode("auto"), "default");
            verify(mm.warns("bypassPermissions") && mm.warns("auto"));
            verify(!mm.warns("dontAsk") && !mm.warns("plan") && !mm.warns(null));
            // Bypass shows as such, in the warning colour.
            s.agent = agent("done", null, { permissionMode: "bypassPermissions" });
            t = texts(s, []);
            compare(t[2], "Bypass");
            const modeChip = mm.children[1];
            compare(modeChip.border.color, Theme.warn);
            // A click asks for the menu (once the row has laid the new
            // labels out).
            waitForRendering(s);
            mouseClick(modeChip);
            compare(modeClicks.count, 1);
            mouseClick(mm.children[0]);
            compare(modelClicks.count, 1);
            // A handed-off session has neither.
            s.agent = { id: "claude-code:t", hosted: false, state: "done", live: null, model: "opus" };
            compare(texts(s, []).indexOf("Opus"), -1);
        }

        function test_a_menu_picks_with_the_keyboard_or_a_typed_value() {
            menu.current = "plan";
            menu.show(Qt.point(10, 10));
            compare(menu.chosen, 1);
            keyClick(Qt.Key_Up);
            keyClick(Qt.Key_Return);
            verify(!menu.open);
            compare(picks.signalArguments[0][0], "default");
            // Other…: a field, and Enter there picks what was typed.
            menu.show(Qt.point(10, 10));
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_Return);
            verify(menu.open && menu.typing);
            keyClick("x");
            keyClick("1");
            keyClick(Qt.Key_Return);
            compare(picks.signalArguments[1][0], "x1");
            menu.show(Qt.point(10, 10));
            keyClick(Qt.Key_Escape);
            verify(!menu.open);
            compare(picks.count, 2);
        }

        function test_a_path_menu_is_a_field_from_the_start() {
            pathMenu.show(Qt.point(10, 10));
            verify(pathMenu.open && pathMenu.typing);
            verify(texts(pathMenu, []).indexOf("Open a design for Fix the bug: an .html file in its worktree.") >= 0);
            keyClick("s");
            keyClick(".");
            keyClick("h");
            keyClick(Qt.Key_Return);
            verify(!pathMenu.open);
            compare(paths.signalArguments[0][0], ".strata/design/s.h");
            // Esc leaves it without a pick.
            pathMenu.show(Qt.point(10, 10));
            keyClick(Qt.Key_Escape);
            verify(!pathMenu.open);
            compare(paths.count, 1);
        }

        function test_an_open_design_shows_a_chip_that_focuses_it() {
            try {
                chipTest();
            } finally {
                s.designOpen = false;
            }
        }

        function chipTest() {
            s.agent = agent("done", null);
            s.designOpen = false;
            compare(texts(s, []).indexOf("◧ design open"), -1);
            s.designOpen = true;
            const t = texts(s, []);
            // First on the right, before the model and mode.
            compare(t.slice(1, 4), ["◧ design open", "Default model", "Ask"]);
            const chip = (function find(item) {
                for (const child of item.children) {
                    if (child instanceof Text && child.text === "◧ design open")
                        return child;
                    const found = find(child);
                    if (found)
                        return found;
                }
                return null;
            })(s);
            // Laid out first, so the click lands on it.
            waitForRendering(s);
            mouseClick(chip.parent);
            compare(designClicks.count, 1);
            // Not for a session handed off to a terminal.
            s.agent = { id: "claude-code:t", hosted: false, state: "running", live: null };
            compare(texts(s, []).indexOf("◧ design open"), -1);
        }

        function test_bypass_defaults_to_cancel() {
            bypass.show("Fix the bug");
            keyClick(Qt.Key_Return);
            verify(!bypass.open);
            bypass.show("Fix the bug");
            keyClick(Qt.Key_Escape);
            compare(confirms.count, 0);
            // Tab to it, then Enter.
            bypass.show("");
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(confirms.count, 1);
            verify(!bypass.open);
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

        function todo(text, status, active) {
            return { text: text, activeForm: active ?? null, status: status };
        }

        function test_the_context_leads_the_stats_once_known() {
            const live = (context, extra) => Object.assign({ tool: null, turnStartedAt: 1000, turnEndedAt: 13000, tokens: 900, costUsd: 0, tasks: [], context: context }, extra ?? {});
            // Not known yet: no figure.
            s.agent = agent("done", live(null));
            compare(texts(s, []).slice(-1), ["turn 12s · 900 tokens"]);
            // Against where Claude Code compacts.
            s.agent = agent("done", live({ tokens: 62000, limit: 100000 }));
            compare(texts(s, []).slice(-2), ["62%", "· turn 12s · 900 tokens"]);
            compare(s.contextColor, Theme.text3);
            s.agent = agent("done", live({ tokens: 84000, limit: 100000 }));
            compare(s.contextColor, Theme.warn);
            s.agent = agent("done", live({ tokens: 101000, limit: 100000 }));
            compare(texts(s, []).slice(-2), ["101%", "· turn 12s · 900 tokens"]);
            compare(s.contextColor, Theme.error);
            // Before any turn: the figure alone.
            s.agent = agent("idle", live({ tokens: 31000, limit: 100000 }, { turnStartedAt: null, turnEndedAt: null }));
            compare(texts(s, []).slice(-1), ["31%"]);
        }

        function test_one_line_per_todo_above_the_tasks() {
            s.agent = agent("running", {
                tool: null, turnStartedAt: 1000, turnEndedAt: null, tokens: 0, costUsd: 0,
                tasks: [task("a", "agent", "Explore", "running")],
                todos: [
                    todo("Read the strip", "completed", "Reading the strip"),
                    todo("Run the tests", "in_progress", "Running the tests"),
                    todo("Write it", "pending")
                ]
            });
            s.now = 39000;
            const t = texts(s, []);
            compare(t.slice(5), ["Read the strip", "Running the tests", "Write it", "sub-agent · Explore", "Task a", "0:38"]);
            // The strip's spinner, the todo in progress, the task.
            compare(spinners(s, []).length, 3);
        }

        function test_todo_lines_outlive_live_updates() {
            failOnWarning(/.*/);
            const live = todos => ({ tool: null, turnStartedAt: 1000, turnEndedAt: null, tokens: 0, costUsd: 0, tasks: [], todos: todos });
            s.agent = agent("running", live([todo("a", "completed"), todo("b", "in_progress", "Doing b")]));
            const before = spinners(s, []);
            compare(before.length, 2);
            s.agent = agent("running", live([todo("a", "completed"), todo("b", "in_progress", "Doing b"), todo("c", "pending")]));
            compare(spinners(s, []), before);
            compare(texts(s, []).slice(-3), ["a", "Doing b", "c"]);
        }

        function test_many_todos_collapse_to_a_count() {
            const todos = [];
            for (let i = 0; i < 7; i++)
                todos.push(todo("Item " + i, i < 3 ? "completed" : i === 3 ? "in_progress" : "pending", "Doing item " + i));
            s.agent = agent("running", { tool: null, turnStartedAt: null, turnEndedAt: null, tokens: 0, costUsd: 0, tasks: [], todos: todos });
            s.todosExpanded = false;
            let t = texts(s, []);
            compare(t[t.length - 1], "▸ Todos · 3 of 7 done · Doing item 3");
            verify(t.indexOf("Item 0") < 0);
            s.todosExpanded = true;
            t = texts(s, []);
            compare(t.slice(-8), ["▾ Todos · 3 of 7 done · Doing item 3", "Item 0", "Item 1", "Item 2", "Doing item 3", "Item 4", "Item 5", "Item 6"]);
            s.todosExpanded = false;
            // Nothing in progress: the count alone.
            const waiting = todos.map(t => todo(t.text, t.status === "in_progress" ? "pending" : t.status, t.activeForm));
            s.agent = agent("idle", { tool: null, turnStartedAt: null, turnEndedAt: null, tokens: 0, costUsd: 0, tasks: [], todos: waiting });
            t = texts(s, []);
            compare(t[t.length - 1], "▸ Todos · 3 of 7 done");
        }
    }
}
