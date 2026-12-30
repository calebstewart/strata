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
        const answer = Unsent.answered(null, { prompts: back }, "next", edits);
        compare(answer.prompts.map(p => p.text), ["one", "better"]);
        compare(answer.prompts[1].truncated, false);
        compare(back[1].text, "tw");
        compare(answer.closed, ["gone"]);
        // Its own edit is over, whatever came back.
        compare(Unsent.answered(null, { prompts: [] }, "other", edits).closed, ["other"]);
    }

    // The conversation ends between the window's question and its answer:
    // the edit waits for the next one's, whichever is heard of first.
    function test_an_edit_outlives_a_failed_call_data() {
        return [{ tag: "failure first", order: ["old", "next"] }, { tag: "next first", order: ["next", "old"] }];
    }
    function test_an_edit_outlives_a_failed_call(row) {
        let edits = { old: { uuid: "1", text: "better" } };
        let back = [];
        for (const agent of row.order) {
            const gone = agent === "old";
            const answer = Unsent.answered(gone ? { code: -32001, message: "no agent old" } : null,
                gone ? undefined : { prompts: [reply("1", "first")] }, agent, edits);
            back = back.concat(answer.prompts);
            edits = Object.assign({}, edits);
            for (const id of answer.closed)
                delete edits[id];
        }
        compare(back.map(p => p.text), ["better"]);
        compare(edits, {});
    }

    // Enter while they are fetched: the end of the send clears the box.
    function test_they_wait_for_a_send_to_end() {
        const held = [{ tab: "intake", prompts: [reply("1", "one")] }, { tab: "intake", prompts: [reply("2", "two")] }];
        const during = Unsent.place(held, true, { intake: "sent" });
        compare(during.held, held);
        compare(during.texts, {});
        const after = Unsent.place(during.held, false, { intake: "", a: "x" });
        compare(after.held, []);
        compare(after.texts, { intake: "one\n\ntwo" });
        // A send that failed leaves its text.
        compare(Unsent.place(held, false, { intake: "sent" }).texts.intake, "one\n\ntwo\n\nsent");
        compare(Unsent.place([{ tab: "a", prompts: [reply("1", "")] }], false, { a: "x" }).texts, {});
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
