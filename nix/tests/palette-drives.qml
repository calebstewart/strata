// Removable drives (#435) in the palette and the shade (shell/palette/
// drives.js); run by nix/tests/palette-drives.nix. The `drives` part is
// synthetic, shaped as strata-core's (crates/strata-core/src/drives).
import QtQuick
import QtTest
import "../palette/drives.js" as Drv
import "../palette/wifi.js" as Wifi

TestCase {
    name: "PaletteDrives"

    readonly property var t7: ({
            id: "/org/freedesktop/UDisks2/drives/T7",
            label: "Samsung PSSD T7",
            sizeText: "1 TB",
            contents: "exFAT · “T7”",
            encrypted: false,
            locked: false,
            mountable: false,
            mounted: true,
            mounts: ["/run/media/alex/T7"],
            freeText: "412 GB",
            canEject: true,
            busy: ""
        })
    readonly property var cruzer: ({
            id: "/org/freedesktop/UDisks2/drives/Cruzer",
            label: "SanDisk Cruzer",
            sizeText: "32 GB",
            contents: "FAT",
            encrypted: false,
            locked: false,
            mountable: true,
            mounted: false,
            mounts: [],
            freeText: null,
            canEject: true,
            busy: ""
        })
    readonly property var kingston: ({
            id: "/org/freedesktop/UDisks2/drives/Kingston",
            label: "Kingston DataTraveler",
            sizeText: "64 GB",
            contents: "Encrypted",
            encrypted: true,
            locked: true,
            mountable: false,
            mounted: false,
            mounts: [],
            freeText: null,
            canEject: false,
            busy: ""
        })

    function part(drives) {
        return { status: "ready", drives: drives, requests: [] };
    }

    // A mounted drive: Eject and Open in terminal, at its mount point.
    function test_mounted_rows() {
        const rows = Drv.entries(part([t7]));
        compare(rows.map(r => r.label), ["Eject Samsung PSSD T7", "Open Samsung PSSD T7 in terminal"]);
        compare(rows[0].key, "drive-eject:" + t7.id);
        compare(rows[0].hint, "/run/media/alex/T7");
        compare(rows[0].driveCall, { method: "drives.eject", params: { id: t7.id } });
        compare(rows[1].driveCall.method, "drives.open");
        verify(rows[0].extra.indexOf("usb") >= 0);
        verify(rows[0].extra.indexOf("unmount") >= 0);
        compare(rows[0].kind, "action");
    }

    // Not mounted: Mount, and Eject while it can be powered off; a locked
    // container: Unlock…, which closes the palette first.
    function test_unmounted_and_locked_rows() {
        let rows = Drv.entries(part([cruzer]));
        compare(rows.map(r => r.label), ["Mount SanDisk Cruzer", "Eject SanDisk Cruzer"]);
        compare(rows[0].hint, "32 GB · FAT");
        compare(rows[0].driveCall.method, "drives.mount");
        rows = Drv.entries(part([kingston]));
        compare(rows.map(r => r.label), ["Unlock Kingston DataTraveler…"]);
        compare(rows[0].driveCall.method, "drives.unlock");
        verify(rows[0].driveCall.unlock);
        verify(rows[0].extra.indexOf("passphrase") >= 0);
    }

    // A busy drive says so on its rows.
    function test_busy() {
        const busy = Object.assign({}, t7, { busy: "ejecting" });
        const rows = Drv.entries(part([busy]));
        compare(rows[0].hint, "Ejecting…");
        compare(Drv.chips(part([busy]))[0].state, "busy");
        compare(Drv.chips(part([busy]))[0].click, null);
        compare(Drv.chips(part([busy]))[0].eject, null);
    }

    function test_nothing() {
        compare(Drv.entries(null), []);
        compare(Drv.entries(part([])), []);
        compare(Drv.chips(null), []);
    }

    // The shade: mounted first, then by name; what a click does.
    function test_chips() {
        const chips = Drv.chips(part([kingston, cruzer, t7]));
        compare(chips.map(c => c.name), ["Samsung PSSD T7", "Kingston DataTraveler", "SanDisk Cruzer"]);
        compare(chips.map(c => c.state), ["mounted", "locked", "unmounted"]);
        compare(chips.map(c => c.text), ["412 GB free", "locked", "not mounted"]);
        compare(chips[0].click.method, "drives.open");
        compare(chips[1].click.method, "drives.unlock");
        compare(chips[2].click.method, "drives.mount");
        compare(chips[0].eject, { method: "drives.eject", params: { id: t7.id } });
        compare(chips[1].eject, null);
        compare(chips[0].key, t7.id);
    }

    // A drive's passphrase request goes back to `drives`, NetworkManager's
    // to `secrets`; the palette takes both, NetworkManager's first.
    function test_requests() {
        const drive = { id: "drive:1", kind: "drive", subject: "Kingston DataTraveler", fields: [{ key: "passphrase", label: "Passphrase", secret: true }], message: "Passphrase for Kingston DataTraveler", retry: false };
        const wifi = { id: 4, kind: "wifi", ssid: "Home", fields: [{ key: "psk", label: "Password", secret: true }] };
        compare(Drv.requestMethod(drive, "respond"), "drives.respond");
        compare(Drv.requestMethod(wifi, "cancel"), "secrets.cancel");
        compare(Drv.requestMethod(null, "shown"), "secrets.shown");
        compare(Drv.requests({ requests: [wifi] }, { requests: [drive] }).map(r => r.id), [4, "drive:1"]);
        compare(Drv.requests(undefined, null), []);
        // The prompt reads it as it reads NetworkManager's.
        compare(Wifi.title(drive), "Passphrase for Kingston DataTraveler");
        compare(Wifi.keys(drive, 0, false), "Enter unlock  -  Tab show  -  Esc cancel");
        compare(Wifi.answer(drive, { passphrase: "pw" }), { id: "drive:1", values: { passphrase: "pw" } });
        verify(Wifi.masked(drive, 0, false, false));
    }
}
