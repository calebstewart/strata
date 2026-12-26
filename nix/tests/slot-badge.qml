// The slot badge (shell/layout, #442); run by nix/tests/slot-badge.nix.
// slot.js gets Hyprland's answers as plain values, the pill its count and
// whether the pointer is over it.
import QtQuick
import QtTest
import "../layout"
import "../layout/slot.js" as Slot
import ".."

Rectangle {
    width: 400
    height: 200
    color: Theme.background

    SlotPill {
        id: pill

        x: 20
        y: 20
    }

    TestCase {
        name: "SlotBadge"
        when: windowShown

        // A laptop monitor in layout coordinates, beside a larger one.
        readonly property var laptop: ({
                "x": 0,
                "y": 0,
                "width": 1504,
                "height": 1003
            })

        function client(ws, y, extra) {
            return Object.assign({
                "workspace": {
                    "name": ws
                },
                "at": [800, y],
                "floating": false,
                "mapped": true,
                "hidden": false
            }, extra ?? {});
        }

        function test_counts_the_windows_waiting_off_screen() {
            const clients = [client("strata", 0), client("strata", 101003), client("strata", 1203), client("stewos", 101003), client("strata", 101003, {
                    "floating": true
                }), client("strata", -1200, {
                    "size": [700, 1000]
                }), client("strata", 500, {
                    "size": [700, 503]
                })];
            // Far below, just below, and just above (wholly above the top).
            compare(Slot.hiddenCount(clients, laptop, "strata"), 3);
            compare(Slot.hiddenCount(clients, laptop, "stewos"), 1);
            compare(Slot.hiddenCount(clients, laptop, "site"), 0);
            compare(Slot.hiddenCount([], laptop, "strata"), 0);
            compare(Slot.hiddenCount(null, laptop, "strata"), 0);
            compare(Slot.hiddenCount(clients, null, "strata"), 0);
        }

        function test_unmapped_and_hidden_windows_do_not_count() {
            compare(Slot.hiddenCount([client("strata", 101003, {
                        "mapped": false
                    }), client("strata", 101003, {
                        "hidden": true
                    })], laptop, "strata"), 0);
        }

        // Comms and research are special workspaces: `j/clients` and
        // `activespecial` name them "special:comms", and their side windows
        // wait off-screen like a project's.
        function test_special_workspaces() {
            const clients = [client("strata", 101003), client("special:comms", 0), client("special:comms", 1203), client("special:comms", 101003), client("special:research", 1203)];
            compare(Slot.hiddenCount(clients, laptop, Slot.shown("special:comms", "strata")), 2);
            compare(Slot.hiddenCount(clients, laptop, Slot.shown("special:research", "strata")), 1);
            // Closed again: the project's own.
            compare(Slot.hiddenCount(clients, laptop, Slot.shown("", "strata")), 1);
            compare(Slot.shown("", ""), "");
            // activespecial's arguments: [workspace, monitor].
            compare(Slot.special(["special:comms", "eDP-1"], "eDP-1", ""), "special:comms");
            compare(Slot.special(["", "eDP-1"], "eDP-1", "special:comms"), "");
            compare(Slot.special(["special:comms", "DP-2"], "eDP-1", "special:research"), "special:research");
            compare(Slot.special(["special:comms"], "eDP-1", ""), "");
            compare(Slot.special(null, "eDP-1", "special:comms"), "special:comms");
        }

        function test_fullscreen() {
            const clients = [client("strata", 0, {
                    "fullscreen": 0
                }), client("special:comms", 0, {
                    "fullscreen": 2
                }), client("special:research", 0, {
                    "fullscreen": true
                })];
            verify(!Slot.fullscreen(clients, "strata"));
            verify(Slot.fullscreen(clients, "special:comms"));
            verify(Slot.fullscreen(clients, "special:research"));
            verify(!Slot.fullscreen(clients, "site"));
            verify(!Slot.fullscreen(null, "strata"));
            verify(!Slot.fullscreen(clients, ""));
        }

        function test_answers() {
            compare(Slot.parseCursor("1144, 735"), {
                "x": 1144,
                "y": 735
            });
            compare(Slot.parseCursor("-20, 3.5"), {
                "x": -20,
                "y": 3.5
            });
            compare(Slot.parseCursor("1144"), null);
            compare(Slot.parseCursor(""), null);
            compare(Slot.parseClients("[{\"a\": 1}]").length, 1);
            compare(Slot.parseClients("[{\"a\": "), null);
            compare(Slot.parseClients("{}"), null);
        }

        function test_over() {
            const box = {
                "x": 1400,
                "y": 20,
                "width": 60,
                "height": 40
            };
            verify(Slot.over({
                "x": 1400,
                "y": 20
            }, box));
            verify(Slot.over({
                "x": 1459,
                "y": 59
            }, box));
            verify(!Slot.over({
                "x": 1460,
                "y": 30
            }, box));
            verify(!Slot.over(null, box));
            verify(!Slot.over({
                "x": 1,
                "y": 1
            }, null));
        }

        function test_pill() {
            pill.count = 0;
            pill.faded = false;
            tryCompare(pill, "opacity", 0, 2000);
            pill.count = 2;
            tryCompare(pill, "opacity", 1, 2000);
            compare(Slot.label(2), "+2");
            compare(Slot.label(0), "");
            // A rounded square, not a circle or a pill.
            compare(pill.width, pill.height);
            compare(pill.radius, Theme.radiusCard);
            verify(pill.radius < pill.height / 2);
            pill.faded = true;
            tryCompare(pill, "opacity", Theme.slotBadgeFaded, 2000);
            pill.faded = false;
            tryCompare(pill, "opacity", 1, 2000);
        }
    }
}
