// What intake waits on you for, as rows of the inbox (shell/inbox/intake.js);
// run by nix/tests/inbox-intake.nix. The conversations are synthetic.
import QtQuick
import QtTest
import "../inbox/intake.js" as Intake

TestCase {
    name: "InboxIntake"

    readonly property var agents: [{ id: "in1", title: "app intake", projectName: "app", intake: true }]

    function message(id, at) {
        return { id: id, to: { agent: "a", title: "Drawer rows" }, text: "Delete the branch.", targets: [], proposedAt: at };
    }

    function test_nothing_waits() {
        for (const none of [undefined, [], [{ project: 1, agent: "in1", message: null, githubWrite: null }]])
            compare(Intake.rows(none, agents), { messages: [], writes: [] });
    }

    // A message needs you; its text is only on the card.
    function test_a_message_needs_you() {
        const row = Intake.rows([{ project: 1, agent: "in1", message: message(3, 50) }], agents).messages[0];
        compare(row.group, "need");
        compare(row.agent, null);
        compare(row.intake.agent, "in1");
        compare(row.intake.name, "app intake");
        compare(row.intake.project, 1);
        compare(row.intake.projectName, "app");
        compare(row.intake.text, "Message to Drawer rows");
        compare(row.intake.since, 50);
        verify(JSON.stringify(row).indexOf("Delete the branch") < 0);
    }

    // A GitHub change is listed, but not among what needs you.
    function test_a_change_has_its_own_group_data() {
        const item = n => ({ number: n, title: "Rows" });
        return [
            { tag: "create", write: { kind: "create", title: "Group rows" }, text: "New issue in me/app: Group rows" },
            { tag: "update", write: { kind: "update", issue: item(4), title: "New" }, text: "Edit #4 in me/app: Rows" },
            { tag: "close", write: { kind: "close_duplicate", target: item(4), original: item(2) }, text: "Close #4 in me/app as a duplicate of #2" },
            { tag: "newer", write: { kind: "lock" }, text: "A change in me/app" }
        ];
    }
    function test_a_change_has_its_own_group(data) {
        const write = Object.assign({ id: 1, repo: "me/app", proposedAt: 9 }, data.write);
        const rows = Intake.rows([{ project: 1, agent: "in1", githubWrite: write }], agents);
        compare(rows.messages.length, 0);
        compare(rows.writes.length, 1);
        compare(rows.writes[0].group, "github");
        compare(rows.writes[0].intake.text, data.text);
    }

    // The daemon counts from 1 again after a restart.
    function test_the_next_card_is_another_row() {
        const key = m => Intake.rows([{ project: 1, agent: "in1", message: m }], agents).messages[0].key;
        compare(key(message(1, 5)), key(message(1, 5)));
        verify(key(message(1, 5)) !== key(message(1, 6)));
        verify(key(message(1, 5)) !== key(message(2, 5)));
    }

    function test_one_queue_oldest_first() {
        const ask = (id, at) => ({ key: id, request: { askedAt: at } });
        const messages = Intake.rows([
            { project: 2, agent: "in2", message: message(2, 30) }, { project: 1, agent: "in1", message: message(1, 10) }
        ], agents).messages;
        compare(messages.map(r => r.intake.since), [10, 30]);
        compare(messages[1].intake.name, "Project intake");
        const queue = Intake.queue([ask("r:1", 20), ask("r:2", 5)], messages);
        compare(queue.map(r => r.intake ? r.intake.since : r.request.askedAt), [5, 10, 20, 30]);
    }
}
