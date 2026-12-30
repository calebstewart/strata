// Replies that come back to the reply box (shell/agents/unsent.js); run by
// nix/tests/unsent.nix. The replies are synthetic.
import QtQuick
import QtTest
import "../agents/unsent.js" as Unsent

TestCase {
    name: "Unsent"

    function reply(uuid, text, more) {
        return Object.assign({ uuid: uuid, text: text, truncated: false, attachments: [], lost: [] }, more ?? {});
    }

    // What was typed since stays, after them.
    function test_they_join_what_is_typed() {
        const two = [reply("1", "one\nmore"), reply("2", " "), reply("3", "three")];
        compare(Unsent.joined(two, "typed"), "one\nmore\n\nthree\n\ntyped");
        compare(Unsent.joined(two, " \n"), "one\nmore\n\nthree");
        compare(Unsent.joined([], "typed"), "typed");
    }

    // An intake conversation's come back from another agent than the one
    // they were edited in.
    function test_an_edit_comes_back_as_typed() {
        const edits = { gone: { uuid: "2", text: "better" }, other: { uuid: "9", text: "x" } };
        const back = [reply("1", "one"), reply("2", "tw", { truncated: true })];
        const typed = Unsent.asTyped(back, edits);
        compare(typed.map(p => p.text), ["one", "better"]);
        compare(typed[1].truncated, false);
        compare(back[1].text, "tw");
        compare(Unsent.edited(back, edits), ["gone"]);
        compare(Unsent.edited([], edits), []);
    }

    function test_attachments_come_back() {
        const back = [reply("1", "a", { attachments: [{ id: "f" }] }), reply("2", "b"), reply("3", "", { attachments: [{ id: "g" }] })];
        compare(Unsent.attachments(back).map(a => a.id), ["f", "g"]);
        compare(Unsent.attachments([{ uuid: "1" }]), []);
    }

    function test_the_status_says_what_came_back() {
        compare(Unsent.status([], false), "");
        compare(Unsent.status([reply("1", "")], false), "");
        compare(Unsent.status([reply("1", "a")], false),
            "The session ended before taking your reply: it is back in the box.");
        compare(Unsent.status([reply("1", "a"), reply("2", "b", { truncated: true })], true),
            "The orchestrator had not taken 2 replies: they are back in the box. Only the start of one was kept.");
        compare(Unsent.status([reply("1", "", { attachments: [{ id: "f" }], lost: ["a", "b"] })], false),
            "The session ended before taking your reply: its attachments are back. a, b are no longer attached.");
    }
}
