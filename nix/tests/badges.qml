// App badges (shell/badges.js); run by nix/tests/badges.nix. The part is
// shaped as strata-core's `badges` part is (docs/protocol.md).
import QtQuick
import QtTest
import "../badges.js" as Badges

TestCase {
    name: "Badges"

    function badge(app, name, extra) {
        return Object.assign({ app: app, name: name, count: null, progress: null, urgent: false, urgentApproval: null, pulse: false, since: 1, urgentSince: null }, extra ?? {});
    }

    readonly property var chat: badge("org.telegram.desktop", "Telegram", { count: 3, urgent: true, urgentApproval: "approved", pulse: true, urgentSince: 5 })
    readonly property var mail: badge("thunderbird", "Thunderbird", { count: 1200 })
    readonly property var fox: badge("firefox", "Firefox", { progress: 0.644 })
    readonly property var signal: badge("signal-desktop", "Signal", { count: 1, urgent: true, urgentApproval: "pending" })
    readonly property var part: ({ server: "owned", badges: [chat, mail, fox, signal] })

    function test_list_and_pulsing() {
        compare(Badges.list(part).length, 4);
        compare(Badges.list(null), []);
        compare(Badges.list({ server: "owned" }), []);
        // Only an approved urgent badge pulses: Signal waits for its answer.
        compare(Badges.pulsing(part).map(b => b.name), ["Telegram"]);
    }

    function test_count_and_progress_text() {
        compare(Badges.countText(3), "3");
        compare(Badges.countText(999), "999");
        compare(Badges.countText(1000), "999+");
        compare(Badges.countText(0), "");
        compare(Badges.countText(null), "");
        compare(Badges.progressText(0.644), "64%");
        compare(Badges.progressText(2), "100%");
        compare(Badges.progressText(null), "");
        compare(Badges.progressText(NaN), "");
    }

    function test_needs_text() {
        const t = badge("org.telegram.desktop", "Telegram");
        const s = badge("org.signal.Signal", "Signal");
        const e = badge("im.riot.Riot", "Element");
        const agent = { title: "fix the build", state: "needs_permission" };
        const other = { name: "docs", state: "waiting_input" };
        // Agents alone, as before badges.
        compare(Badges.needsText([], []), "");
        compare(Badges.needsParts([], []), { lead: "", tail: "" });
        compare(Badges.needsText([], [agent]), "fix the build needs you");
        compare(Badges.needsText([], [agent, other]), "2 agents need you");
        compare(Badges.needsText([], [{}]), "an agent needs you");
        // Apps, then agents, the first two named.
        compare(Badges.needsText([t], []), "Telegram needs you");
        compare(Badges.needsParts([t], []), { lead: "Telegram", tail: " needs you" });
        compare(Badges.needsText([t, s], []), "Telegram, Signal need you");
        compare(Badges.needsText([t, s, e], []), "Telegram, Signal +1 need you");
        compare(Badges.needsText([t], [agent]), "Telegram, fix the build need you");
        compare(Badges.needsText([t], [agent, other]), "Telegram, 2 agents need you");
        compare(Badges.needsText([t, s], [agent, other]), "Telegram, Signal +1 need you");
        // No name: the app id.
        compare(Badges.needsText([badge("org.example.App", "")], []), "org.example.App needs you");
    }

    function test_grid() {
        const many = [];
        for (let i = 0; i < 14; i++)
            many.push(badge("a" + i, "A" + i));
        // Everything fits: lines of four.
        const few = Badges.grid(many.slice(0, 6), 4, 2);
        compare(few.length, 2);
        compare(few[0].chips.length, 4);
        compare(few[1].chips.map(c => c.key), ["a4", "a5"]);
        compare(few[0].key, "a0");
        // Exactly two lines: no "+N more".
        compare(Badges.grid(many.slice(0, 8), 4, 2)[1].chips.length, 4);
        compare(Badges.grid(many.slice(0, 8), 4, 2)[1].chips[3].badge.app, "a7");
        // Past that, the last place counts the rest.
        const full = Badges.grid(many, 4, 2);
        compare(full.length, 2);
        compare(full[1].chips.length, 4);
        compare(full[1].chips[3].more, 7);
        compare(full[1].chips[3].badge, undefined);
        compare(full[1].chips[2].badge.app, "a6");
        compare(Badges.grid([], 4, 2), []);
        compare(Badges.grid(undefined, 4, 2), []);
    }

    function test_by_app() {
        const map = Badges.byApp(part);
        compare(Badges.forEntry(map, "thunderbird.desktop").count, 1200);
        compare(Badges.forEntry(map, "firefox").progress, 0.644);
        compare(Badges.forEntry(map, "gimp"), null);
        // An id that ends in ".desktop" itself.
        compare(Badges.forEntry(map, "org.telegram.desktop").count, 3);
        compare(Badges.forEntry(map, "org.telegram.desktop.desktop").count, 3);
        compare(Badges.forEntry(Badges.byApp(null), "firefox"), null);
    }

    function test_window_for() {
        const windows = [
            { address: "0x1", class: "Alacritty" },
            { address: "0x2", class: "TelegramDesktop" },
            { address: "0x3", class: "thunderbird" },
            { address: "0x4", class: "TelegramDesktop" }
        ];
        const entryOf = cls => cls === "TelegramDesktop" ? "org.telegram.desktop" : cls === "thunderbird" ? "thunderbird.desktop" : "";
        compare(Badges.windowFor(windows, "org.telegram.desktop", entryOf).address, "0x2");
        compare(Badges.windowFor(windows, "Thunderbird", entryOf).address, "0x3");
        compare(Badges.windowFor(windows, "thunderbird", entryOf).address, "0x3");
        compare(Badges.windowFor(windows, "signal-desktop", entryOf), null);
        compare(Badges.windowFor(windows, "", entryOf), null);
        compare(Badges.windowFor(null, "x", null), null);
    }

    // A chip's click, or Enter on the palette's badge row (#563): its
    // window, else a launch from its desktop entry, else nothing.
    function test_activate() {
        const windows = [{ address: "0x2", class: "TelegramDesktop" }];
        const entries = {
            TelegramDesktop: { id: "org.telegram.desktop" },
            "org.telegram.desktop": { id: "org.telegram.desktop", execString: "telegram-desktop" },
            thunderbird: { id: "thunderbird", execString: "thunderbird", workingDirectory: "", runInTerminal: false }
        };
        const entryOf = id => entries[id] ?? null;
        let calls = [];
        let listErr = null;
        const call = (method, params, cb) => {
            calls.push({ method: method, params: params });
            if (method === "window.list")
                cb(listErr, listErr ? null : windows);
            else if (cb)
                cb(null, null);
        };
        let acted = [];
        const done = a => acted.push(a);

        // A window: focused.
        Badges.activate(chat, call, entryOf, done);
        compare(calls.map(c => c.method), ["window.list", "window.focus"]);
        compare(calls[1].params, { address: "0x2" });
        compare(acted, [true]);

        // No window: launched, named for its entry.
        calls = [];
        acted = [];
        Badges.activate(mail, call, entryOf, done);
        compare(calls.map(c => c.method), ["window.list", "app.launch"]);
        compare(calls[1].params.exec, "thunderbird");
        compare(calls[1].params.name, "thunderbird");
        compare(calls[1].params.cwd, undefined);
        compare(calls[1].params.terminal, undefined);
        compare(acted, [true]);

        // Neither a window nor an entry to start: nothing.
        calls = [];
        acted = [];
        Badges.activate(signal, call, entryOf, done);
        compare(calls.map(c => c.method), ["window.list"]);
        compare(acted, [false]);

        // window.list failed: launched instead.
        calls = [];
        acted = [];
        listErr = { message: "down" };
        Badges.activate(chat, call, entryOf, done);
        compare(calls.map(c => c.method), ["window.list", "app.launch"]);
        compare(acted, [true]);

        // No badge: nothing is asked.
        calls = [];
        acted = [];
        Badges.activate(null, call, entryOf, done);
        compare(calls, []);
        compare(acted, [false]);
    }
}
