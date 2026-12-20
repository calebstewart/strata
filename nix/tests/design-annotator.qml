// The annotator (shell/design/annotator.js, through DesignPage.qml) under
// qmltestrunner, offscreen; run by nix/tests/design-page.nix with the pages
// in nix/tests/design-page/.
//
// - Nothing the page does picks an anchor or a pin (hostile.html): not a
//   console message shaped like a note, not a postMessage shaped like a
//   channel call, not its own QWebChannel and `qt`, not synthetic clicks
//   or a selection it made, not taking the layer away. The user's own
//   clicks do, and in Annotate mode the page's handlers never see them.
// - Anchors (anchors.html): each element's selector matches it and nothing
//   else, the box is in page coordinates, and a drag is one text anchor
//   (the click that ends it is not an element click).
// - Re-anchoring (moved.html, the same design revised): notes find their
//   element or text again after things moved, and one that cannot be
//   placed is listed, not dropped.
// - design.note.add's bounds: every anchor field is cut to them.
import QtQuick
import QtTest
import QtWebEngine
import "../design"

Item {
    id: top

    width: 800
    height: 600

    // Replaced by design-page.nix: the design directory.
    readonly property string dir: "@DESIGN_DIR@"

    // Anchors picked on anchors.html, by data-t, for the re-anchoring test.
    property var picked: ({})

    DesignPage {
        id: page

        anchors.fill: parent
    }

    SignalSpy {
        id: picks

        target: page
        signalName: "picked"
    }

    SignalSpy {
        id: pins

        target: page
        signalName: "pinClicked"
    }

    SignalSpy {
        id: console_

        target: page.view
        signalName: "javaScriptConsoleMessage"
    }

    TestCase {
        name: "DesignAnnotator"
        when: windowShown

        // `code` run in the page's own (main) world, and its value.
        function js(code) {
            let out;
            let done = false;
            page.view.runJavaScript(code, r => {
                out = r;
                done = true;
            });
            tryVerify(() => done, 5000, "ran " + code);
            return out;
        }

        // The page's window.results once it set `done`.
        function results() {
            let out;
            tryVerify(() => {
                out = js("window.results && window.results.done ? JSON.stringify(window.results) : ''");
                return typeof out === "string" && out !== "";
            }, 15000, "the page finished");
            return JSON.parse(out);
        }

        function show(name) {
            // Marks the page shown now, to tell when it is replaced.
            if (page.view.url.toString() !== "")
                js("window.__oldPage = true");
            page.show(top.dir + "/" + name);
            tryVerify(() => page.view && !page.view.loading && page.view.loadProgress === 100 && page.localPath(page.view.url.toString()) === top.dir + "/" + name && js("window.__oldPage === undefined"), 15000, "showed " + name);
            tryVerify(() => page.placed, 5000, "the annotator placed the notes");
        }

        // An element's rect in the viewport: [x, y, w, h].
        function rectOf(selector) {
            return js("(() => { const r = document.querySelector(" + JSON.stringify(selector) + ").getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()");
        }

        // Where `part` is in the text of `selector`: the rects of its
        // first and last characters, and of the whole of it.
        function textRects(selector, part) {
            return js("(() => { const el = document.querySelector(" + JSON.stringify(selector) + "); const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT); " + "for (let n = w.nextNode(); n; n = w.nextNode()) { const i = n.data.indexOf(" + JSON.stringify(part) + "); if (i < 0) continue; " + "const rect = (a, b) => { const r = document.createRange(); r.setStart(n, a); r.setEnd(n, b); const q = r.getBoundingClientRect(); return [q.left, q.top, q.width, q.height]; }; " + "return { first: rect(i, i + 1), last: rect(i + " + part.length + " - 1, i + " + part.length + "), whole: rect(i, i + " + part.length + ") }; } return null; })()");
        }

        function click(rect) {
            verify(rect && rect.length === 4, "an element's rect: " + JSON.stringify(rect));
            mouseClick(page.view, rect[0] + rect[2] / 2, rect[1] + rect[3] / 2);
        }

        function drag(selector, part) {
            const t = textRects(selector, part);
            verify(t, "found " + part);
            const y = t.first[1] + t.first[3] / 2;
            const x0 = t.first[0] + 1;
            const x1 = t.last[0] + t.last[2] - 1;
            mousePress(page.view, x0, y, Qt.LeftButton);
            for (let i = 1; i <= 5; i++)
                mouseMove(page.view, x0 + (x1 - x0) * i / 5, y, -1, Qt.LeftButton);
            mouseRelease(page.view, x1, y, Qt.LeftButton);
        }

        function lastPick() {
            return picks.signalArguments[picks.count - 1][0];
        }

        // `selector` matches the element marked data-t=`t` and nothing else.
        function selects(selector, t) {
            return js("(() => { try { const all = document.querySelectorAll(" + JSON.stringify(selector) + "); return all.length === 1 && all[0] === document.querySelector('[data-t=\"" + t + "\"]'); } catch (e) { return false; } })()");
        }

        function near(a, b, what) {
            verify(a && b && Math.abs(a.x - b[0]) <= 1 && Math.abs(a.y - b[1]) <= 1 && Math.abs(a.width - b[2]) <= 1 && Math.abs(a.height - b[3]) <= 1, what + ": " + JSON.stringify(a) + " vs " + JSON.stringify(b));
        }

        function test_1_page_cannot_add_notes() {
            page.exploring = false;
            page.notes = [
                {
                    id: "1",
                    n: 1,
                    kind: "element",
                    note: "a saved note",
                    selector: "#target",
                    tag: "div",
                    excerpt: "Target",
                    box: [40, 40, 120, 40]
                }
            ];
            picks.clear();
            pins.clear();
            show("hostile.html");
            const r = results();
            // Again, now that the annotator is connected (its notes are
            // placed), and with the pin's layer in place.
            const forgedClicks = js("window.forge()");
            verify(forgedClicks > r.afterLoadClicks, "the synthetic clicks reached the page's own handlers");
            wait(500);
            compare(picks.count, 0, "nothing the page did picked an anchor");
            compare(pins.count, 0, "nothing the page did clicked a pin");
            compare(r.qt, "undefined", "the page has no qt");
            compare(r.channel, "undefined", "the page has no QWebChannel");
            verify(!r.fakeChannel, "nothing used the page's own QWebChannel");
            compare(r.sent.length, 0, "nothing sent through the page's own qt");
            verify(r.afterLoadClicks > 0, "the page's synthetic clicks reached its own handlers");
            // Control: the forged note did arrive, on the console, which
            // nothing reads.
            verify(console_.count > 0, "the forged console message arrived");
            verify(r.layerSeen > 0, "the page found the layer and took it away");
            compare(r.layerShadow, "closed", "and could not see into it");
            verify(page.placement["1"], "the note is still placed");
            compare(page.unplaced.length, 0);

            // The user's own click is an anchor, and the page never sees it.
            const before = results().pageClicks;
            click(rectOf("#target"));
            tryVerify(() => picks.count === 1, 3000, "a click picks the element");
            const a = lastPick();
            compare(a.kind, "element");
            compare(a.selector, "#target");
            compare(a.tag, "div");
            compare(a.excerpt, "Target");
            compare(results().pageClicks, before, "the page's handlers saw no click in Annotate mode");

            // A pin, though the page keeps taking the layer away.
            const pin = page.placement["1"];
            mouseClick(page.view, pin.x + pin.width, pin.y);
            tryVerify(() => pins.count === 1, 3000, "the pin was clicked");
            compare(pins.signalArguments[0][0], "1");
            compare(picks.count, 1, "a pin click is not an element click");

            // Explore: clicks go to the page.
            page.exploring = true;
            wait(300);
            click(rectOf("#target"));
            tryVerify(() => results().pageClicks > before, 3000, "the page sees clicks in Explore");
            compare(picks.count, 1, "no anchor in Explore");
            page.exploring = false;
        }

        function test_2_anchors() {
            page.notes = [];
            page.exploring = false;
            show("anchors.html");
            for (const t of ["b1", "b2", "b3", "h"]) {
                const n = picks.count;
                click(rectOf("[data-t=\"" + t + "\"]"));
                tryVerify(() => picks.count === n + 1, 3000, "picked " + t);
                const a = lastPick();
                compare(a.kind, "element");
                verify(selects(a.selector, t), t + ": " + a.selector + " matches it alone");
                top.picked[t] = a;
            }
            compare(top.picked.b1.excerpt, "Save");
            compare(top.picked.b2.tag, "button");
            compare(top.picked.h.excerpt, "Notifications");

            // The box is in page coordinates, wherever the page is scrolled.
            js("window.scrollTo(0, 1500)");
            wait(300);
            compare(js("window.scrollY"), 1500);
            const low = rectOf("[data-t=lowb]");
            verify(low[1] > 0 && low[1] + low[3] < top.height, "lowb is in view: " + JSON.stringify(low));
            let n = picks.count;
            click(low);
            tryVerify(() => picks.count === n + 1, 3000, "picked lowb");
            const lowb = lastPick();
            verify(selects(lowb.selector, "lowb"), lowb.selector);
            compare(lowb.box[1], Math.round(low[1] + 1500), "box y is the page's, not the viewport's");
            near(lowb.rect, low, "rect is the viewport's");
            top.picked.lowb = lowb;
            js("window.scrollTo(0, 0)");
            wait(300);

            // A drag is one text anchor: the click that ends it is not an
            // element click.
            n = picks.count;
            drag("[data-t=p]", "how we reach you when a deploy fails");
            tryVerify(() => picks.count === n + 1, 3000, "the drag picked text");
            wait(300);
            compare(picks.count, n + 1, "and nothing else");
            const long = lastPick();
            compare(long.kind, "text");
            compare(long.quote, "how we reach you when a deploy fails");
            verify(long.prefix.endsWith("Notifications Choose "), JSON.stringify(long.prefix));
            verify(long.suffix.startsWith(" or a teammate mentions you."), JSON.stringify(long.suffix));
            verify(selects(long.start[0], "p"), long.start[0]);
            compare(long.start[1], "Choose ".length);
            compare(long.end[1], "Choose how we reach you when a deploy fails".length);
            top.picked.long = long;

            n = picks.count;
            drag("[data-t=p]", "how we reach you");
            tryVerify(() => picks.count === n + 1, 3000, "the drag picked text");
            top.picked.short = lastPick();
            compare(top.picked.short.quote, "how we reach you");

            // A plain click after a selection is an element click.
            n = picks.count;
            click(rectOf("[data-t=h]"));
            tryVerify(() => picks.count === n + 1, 3000, "picked h again");
            compare(lastPick().kind, "element");
        }

        function test_3_reanchoring() {
            const p = top.picked;
            verify(p.long && p.short && p.b1 && p.b2 && p.b3 && p.h && p.lowb, "test_2 picked every anchor");
            const keys = ["b1", "b2", "b3", "h", "lowb", "long", "short"];
            const notes = keys.map((k, i) => Object.assign(page.noteInput(p[k], "note " + k), {
                        id: k,
                        n: i + 1
                    }));
            notes.push({
                id: "gone",
                n: 8,
                kind: "text",
                note: "on text no longer there",
                quote: "words nobody wrote",
                prefix: "",
                suffix: "",
                start: ["#intro > p", 0],
                end: ["#intro > p", 18]
            });
            page.notes = notes;
            tryVerify(() => keys.every(k => page.placement[k]), 3000, "placed on anchors.html");
            compare(page.unplaced, ["gone"]);

            show("moved.html");
            tryVerify(() => page.placement.b1 && page.placement.long, 3000, "placed on moved.html");
            for (const t of ["b1", "b2", "h", "lowb"])
                near(page.placement[t], rectOf("[data-t=\"" + t + "\"]"), t + " found again");
            near(page.placement.long, textRects("[data-t=p]", "how we reach you when a deploy fails").whole, "the quote found where it moved");
            near(page.placement.short, textRects("[data-t=p]", "how we reach you").whole, "the short quote by its prefix and suffix, not by its old selector");
            compare(page.unplaced.slice().sort(), ["b3", "gone"], "what cannot be placed is listed");

            // The page moving things itself, without a reload.
            js("document.body.prepend(document.querySelector('[data-t=h]'))");
            tryVerify(() => {
                const r = rectOf("[data-t=h]");
                const a = page.placement.h;
                return a && Math.abs(a.y - r[1]) <= 1 && Math.abs(a.x - r[0]) <= 1;
            }, 3000, "the pin follows an element the page moved");
            page.notes = [];
        }

        function test_4_bounds() {
            const long = n => "x".repeat(n);
            const e = page.noteInput({
                kind: "element",
                selector: long(2000),
                tag: "Foo:Bar",
                excerpt: "😀".repeat(500),
                box: [NaN, 3e9, -5, 7.6],
                rect: Qt.rect(0, 0, 1, 1)
            }, "my note");
            compare(e.selector.length, 1024);
            compare(Array.from(e.excerpt).length, 200, "cut by characters, not UTF-16 units");
            compare(e.tag, "foobar");
            compare(e.box, [0, 1e7, 0, 8]);
            compare(e.note, "my note");
            verify(!("rect" in e), "nothing but NoteInput's fields");

            const t = page.noteInput({
                kind: "text",
                quote: long(3000),
                prefix: "a" + long(100),
                suffix: long(100) + "b",
                start: [long(1500), -3],
                end: ["p", 12.4],
                rect: Qt.rect(0, 0, 1, 1)
            }, "my note");
            compare(t.quote.length, 1000);
            compare(t.prefix, long(40), "the last 40 before");
            compare(t.suffix, long(40), "the first 40 after");
            compare(t.start, [long(1024), 0]);
            compare(t.end, ["p", 12]);
            compare(Object.keys(t).sort(), ["end", "kind", "note", "prefix", "quote", "start", "suffix"]);
        }
    }
}
