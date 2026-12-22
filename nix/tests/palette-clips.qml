// The palette's clipboard history rows (shell/palette/clips.js); run by
// nix/tests/palette-clips.nix. The clips are synthetic, shaped as
// strata-core's clipboard.list sends them.
import QtQuick
import QtTest
import "../palette/clips.js" as Clips

TestCase {
    name: "PaletteClips"

    readonly property real now: 1000000000000

    function text(id, preview, lines, extra) {
        return Object.assign({ id: id, kind: "text", at: now - 30000, bytes: preview.length, lines: lines, preview: preview, search: preview }, extra ?? {});
    }

    readonly property var clips: [
        text(3, "cargo test", 1),
        text(2, "pub fn register(\n    let p =   palette.clone();\n    more", 31, { at: now - 8 * 60000, bytes: 1229 }),
        { id: 4, kind: "image", at: now - 12 * 60000, bytes: 1468006, mime: "image/png", width: 1920, height: 1080, path: "/run/user/1000/strata/clipboard/4.png" },
        { id: 5, kind: "files", at: now - 2 * 3600000, bytes: 60, files: [{ name: "design.md", dir: "/home/u/docs/" }, { name: "usage.md", dir: "/home/u/docs/" }] }
    ]

    // Newest first, as sent; keys never collide with other entries.
    function test_rows_keep_the_order_they_came_in() {
        const list = Clips.entries(clips, now);
        compare(list.map(e => e.key), ["clip:3", "clip:2", "clip:4", "clip:5"]);
        compare(list.map(e => e.kind), ["clip", "clip", "image", "files"]);
        compare(list[0].clip, clips[0]);
        compare(Clips.entries(null, now), []);
    }

    // A text's first two lines, joined, with runs of spaces collapsed; an
    // image's size and type; the files' names.
    function test_labels() {
        const list = Clips.entries(clips, now);
        compare(list[0].label, "cargo test");
        compare(list[1].label, "pub fn register( ↵ let p = palette.clone();");
        compare(list[2].label, "Image · 1920×1080 PNG");
        compare(list[3].label, "design.md, usage.md");
        compare(Clips.label(text(9, "\n\n  only  \n", 3)), "only");
    }

    function test_hints() {
        const list = Clips.entries(clips, now);
        compare(list[0].hint, "just now");
        compare(list[1].hint, "8 min · 31 lines");
        compare(list[2].hint, "12 min · 1.4 MiB");
        compare(list[3].hint, "2 h · 2 files");
        compare(Clips.age(now - 3 * 86400000, now), "3 d");
        compare(Clips.age(now + 5000, now), "just now");
        compare(Clips.size(41), "41 B");
        compare(Clips.size(1229), "1.2 KiB");
    }

    // What the search matches besides the label.
    function test_search_text() {
        const list = Clips.entries(clips, now);
        compare(list[1].extra, clips[1].search);
        verify(list[2].extra.indexOf("screenshot") >= 0);
        compare(list[2].icon, "file:///run/user/1000/strata/clipboard/4.png");
        compare(list[3].extra, "/home/u/docs/design.md /home/u/docs/usage.md");
    }

    // The footer says how much the preview leaves out.
    function test_footer() {
        compare(Clips.footer(clips[0]), { more: "", info: "1 line · 10 B" });
        compare(Clips.footer(clips[1]), { more: "▾ 23 more lines", info: "31 lines · 1.2 KiB" });
        compare(Clips.footer(text(1, "x", 9)).more, "▾ 1 more line");
        compare(Clips.footer(clips[2]), { more: "", info: "1920×1080 · 1.4 MiB" });
        compare(Clips.footer(clips[3]), { more: "", info: "2 files" });
        const many = { kind: "files", files: Array.from({ length: 10 }, (_, i) => ({ name: "f" + i, dir: "/" })) };
        compare(Clips.footer(many).more, "▾ 2 more files");
        compare(Clips.previewLines, 8);
    }

    function test_empty_states() {
        compare(Clips.emptyText({ error: true, enabled: true }), "Clipboard history needs strata-core");
        compare(Clips.emptyText({ enabled: false }), "Clipboard history is off");
        compare(Clips.emptyText({ enabled: true, loading: true }), "");
        compare(Clips.emptyText({ enabled: true, query: "x" }), "No matches");
        compare(Clips.emptyText({ enabled: true, query: "" }), "Nothing copied since the screen was unlocked");
    }
}
