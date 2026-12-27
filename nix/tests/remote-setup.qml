// Remote access's setup dialog (shell/agents/RemoteSetup.qml); run by
// nix/tests/remote-setup.nix. The agentRemote part is synthetic, shaped
// as strata-core publishes it.
import QtQuick
import QtTest
import ".."
import "../agents"

Item {
    id: top

    width: 760
    height: 900

    RemoteSetup {
        id: dialog

        width: top.width
        height: top.height
    }

    function remote(extra) {
        return Object.assign({
            enabled: true,
            configured: true,
            generation: 2,
            settings: { allowOversized: false, freeText: false, deskDelaySecs: 30, relay: false, relayAway: true, newLevel: "off" },
            status: "connected",
            detail: "strata-laptop in Mine, answering @caleb",
            link: null,
            server: null,
            others: [],
            confirmed: null
        }, extra ?? {});
    }

    readonly property var found: ({
        status: "error",
        detail: "\"Mine\" has others in it: confirm them to go on, or remove them",
        server: { id: "1234567890123456789", name: "Mine" },
        others: [
            { id: "987654321098765432", name: "strata-desk", bot: true, admin: false, confirmed: true },
            { id: "555", name: "MEE6", bot: true, admin: true, confirmed: false },
            { id: "777", name: "alex", bot: false, admin: false, confirmed: false }
        ]
    })

    TestCase {
        name: "RemoteSetup"
        when: windowShown

        function init() {
            StrataState.parts = { agentRemote: top.remote() };
            StrataState.calls = [];
            dialog.show("");
        }

        function cleanup() {
            dialog.close();
        }

        function calls(method) {
            return StrataState.calls.filter(c => c.method === method);
        }

        // Every visible item under `item` for which `pred` holds.
        function findAll(item, pred) {
            let out = [];
            for (const child of item.children) {
                if (!child.visible)
                    continue;
                if (pred(child))
                    out.push(child);
                out = out.concat(findAll(child, pred));
            }
            return out;
        }

        function button(label) {
            const found = findAll(dialog, i => i.label === label);
            return found.length > 0 ? found[0] : null;
        }

        function texts() {
            return findAll(dialog, i => typeof i.text === "string" && i.font !== undefined && i.label === undefined).map(i => i.text);
        }

        function test_1_nobody_else_offers_no_confirm() {
            compare(dialog.others.length, 0);
            compare(button("Go on with them in the server"), null);
            verify(button("Save") !== null);
            verify(button("Save").primary);
        }

        function test_2_others_are_listed_and_confirmed_exactly() {
            StrataState.parts = { agentRemote: top.remote(top.found) };
            compare(dialog.others.length, 3);
            const all = texts();
            verify(all.indexOf("strata-desk") >= 0, all);
            verify(all.indexOf("alex") >= 0, all);
            verify(all.some(t => t.startsWith("bot · Administrator")), all);
            verify(all.indexOf("person · new") >= 0, all);
            verify(all.indexOf("bot · confirmed") >= 0, all);
            // Shown when the dialog opens, before any Save.
            verify(all.some(t => t.indexOf("has others in it") >= 0), all);
            const go = button("Go on with them in the server");
            verify(go !== null);
            verify(go.primary);
            verify(!button("Save").primary);
            wait(50);
            grabImage(top).save(Out.dir + "/others.png");

            mouseClick(go);
            const sent = calls("agent.remote.confirm");
            compare(sent.length, 1);
            compare(sent[0].params.server, "1234567890123456789");
            compare(JSON.stringify(sent[0].params.members), JSON.stringify(["987654321098765432", "555", "777"]));
            // Once is enough while it is on its way.
            mouseClick(button("Confirming…"));
            compare(calls("agent.remote.confirm").length, 1);
            sent[0].callback(null);
            verify(dialog.saved);
            compare(dialog.error, "");
        }

        function test_3_a_refused_confirm_says_why() {
            StrataState.parts = { agentRemote: top.remote(top.found) };
            mouseClick(button("Go on with them in the server"));
            calls("agent.remote.confirm")[0].callback({ message: "who is in the server changed: look again before confirming" });
            compare(dialog.error, "who is in the server changed: look again before confirming");
            verify(!dialog.confirming);
        }

        function test_4_no_list_without_the_server_or_the_error() {
            StrataState.parts = { agentRemote: top.remote(Object.assign({}, top.found, { server: null })) };
            compare(dialog.others.length, 0);
            StrataState.parts = { agentRemote: top.remote(Object.assign({}, top.found, { status: "connected" })) };
            compare(dialog.others.length, 0);
            compare(button("Go on with them in the server"), null);
        }
    }
}
