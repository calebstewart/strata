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
// - Quotes read as the page does (joined.html, elements with no whitespace
//   between them): a space between blocks, controls and cells, only a
//   drop-down's shown option, no hidden text; and a note quoted the old
//   way, without those spaces, is placed by its endpoints.
// - design.note.add's bounds: every anchor field is cut to them.
// - The background (background.html): a click on html or body itself
//   picks nothing and dismisses; a full-page wrapper is still an element,
//   a drag that starts on the background is still text, and saved notes
//   on html or body are still placed and their pins still open them.
// - Questions (questions.html, #132): a click on a marked question's
//   control or label reaches the page in Annotate mode and is its answer
//   (the legend still pins a note); typing in a text field answers after
//   a pause, the field still focused; the page changing a control itself
//   is none; the unsent answers are put back after a reload, have no pin,
//   and one whose question is gone is unplaced.
// - Revisions: the blocks marked with the current revision are counted.
// - Crops: crop() gives a PNG of the rect, and nothing for a rect out of
//   view.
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
        id: answers

        target: page
        signalName: "answered"
    }

    SignalSpy {
        id: dismisses

        target: page
        signalName: "dismissed"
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

        // A drag from the first character of `part` in `selector` to the
        // last of `toPart` in `toSelector`.
        function dragAcross(selector, part, toSelector, toPart) {
            const a = textRects(selector, part);
            const b = textRects(toSelector, toPart);
            verify(a && b, "found " + part + " and " + toPart);
            const x0 = a.first[0] + 1;
            const y0 = a.first[1] + a.first[3] / 2;
            const x1 = b.last[0] + b.last[2] - 1;
            const y1 = b.last[1] + b.last[3] / 2;
            mousePress(page.view, x0, y0, Qt.LeftButton);
            for (let i = 1; i <= 5; i++)
                mouseMove(page.view, x0 + (x1 - x0) * i / 5, y0 + (y1 - y0) * i / 5, -1, Qt.LeftButton);
            mouseRelease(page.view, x1, y1, Qt.LeftButton);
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

        function test_5_quotes_read_as_shown() {
            page.notes = [];
            page.exploring = false;
            show("joined.html");
            const picked = {};
            const pick = (key, selector, part, toSelector, toPart) => {
                const n = picks.count;
                dragAcross(selector, part, toSelector, toPart);
                tryVerify(() => picks.count === n + 1, 3000, "the drag picked " + key);
                const a = lastPick();
                compare(a.kind, "text", key);
                picked[key] = a;
                return a;
            };

            // Sibling blocks, and a <select> with one option shown.
            const blocks = pick("blocks", "[data-t=label]", "Other", "[data-t=hint]", "Misc");
            compare(blocks.quote, "Other stuff Misc");
            verify(blocks.suffix.startsWith(" Alert rule When A deploy fails Notify"), JSON.stringify(blocks.suffix));
            const select = pick("select", "[data-t=rule]", "Alert", "[data-t=notify]", "Notify");
            compare(select.quote, "Alert rule When A deploy fails Notify");
            verify(select.prefix.endsWith("Other stuff Misc "), JSON.stringify(select.prefix));

            // Hidden text (the hidden attribute, display: none, visibility:
            // hidden) is left out; table cells and a <br> are apart.
            const hidden = pick("hidden", "[data-t=shown]", "Shown", "[data-t=after]", "that");
            compare(hidden.quote, "Shown cell one cell two After that");

            // The other option shown instead: the quote follows the page.
            js("document.querySelector('select').selectedIndex = 2");
            const again = pick("again", "[data-t=rule]", "Alert", "[data-t=notify]", "Notify");
            compare(again.quote, "Alert rule When Any deploy event Notify");
            js("document.querySelector('select').selectedIndex = 0");

            // Placed by their quotes, and notes quoted before the index
            // had the spaces (#161) by their endpoints, on the same text.
            const notes = ["blocks", "select", "hidden"].map((k, i) => Object.assign(page.noteInput(picked[k], "note " + k), {
                        id: k,
                        n: i + 1
                    }));
            const old = (k, quote, n) => Object.assign(page.noteInput(picked[k], "old " + k), {
                    id: "old-" + k,
                    n,
                    quote,
                    prefix: "",
                    suffix: ""
                });
            notes.push(old("blocks", "Other stuffMisc", 4));
            notes.push(old("select", "Alert ruleWhenA deploy failsA deploy succeedsAny deploy eventNotify", 5));
            notes.push(old("hidden", "Shownsecrethiddenghostcell onecell twoAfterthat", 6));
            // Endpoints that no longer hold the quote place nothing.
            notes.push(old("blocks", "Other stuffMore", 7));
            notes[6].id = "changed";
            page.notes = notes;
            tryVerify(() => ["blocks", "select", "hidden", "old-blocks", "old-select", "old-hidden"].every(k => page.placement[k]), 3000, "placed on joined.html");
            for (const k of ["blocks", "select", "hidden"]) {
                const a = page.placement[k];
                const b = page.placement["old-" + k];
                near(b, [a.x, a.y, a.width, a.height], "the old " + k + " note is where the new one is");
            }
            compare(page.unplaced, ["changed"]);
            page.notes = [];
        }

        function test_6_select_change_relocates() {
            page.notes = [];
            page.exploring = false;
            show("joined.html");
            const n = picks.count;
            dragAcross("[data-t=rule]", "Alert", "[data-t=notify]", "Notify");
            tryVerify(() => picks.count === n + 1, 3000, "picked");
            compare(lastPick().quote, "Alert rule When A deploy fails Notify");
            page.notes = [Object.assign(page.noteInput(lastPick(), "across the select"), {
                    id: "s",
                    n: 1
                })];
            tryVerify(() => page.placement.s, 3000, "placed");

            // Another option shown, with no node changed: by a user's
            // change, the note no longer reads as it did; by the page
            // putting it back (and telling us), it does again.
            const choose = (index, type) => js("(() => { const s = document.querySelector('select'); s.selectedIndex = " + index + "; s.dispatchEvent(new Event('" + type + "', { bubbles: true })); })()");
            choose(2, "change");
            tryVerify(() => page.unplaced.indexOf("s") >= 0, 3000, "unplaced when another option is shown");
            choose(0, "input");
            tryVerify(() => page.placement.s && page.unplaced.indexOf("s") < 0, 3000, "placed again");
            page.notes = [];
        }

        // A note, from a drag across `selector`'s `part` to `toSelector`'s
        // `toPart`, with its quote, prefix and suffix as given.
        function oldNote(id, n, from, part, to, toPart, quote) {
            const count = picks.count;
            dragAcross(from, part, to, toPart);
            tryVerify(() => picks.count === count + 1, 3000, "picked " + id);
            return Object.assign(page.noteInput(lastPick(), id), {
                id,
                n,
                quote,
                prefix: "",
                suffix: ""
            });
        }

        function test_7_text_index_edges() {
            page.notes = [];
            page.exploring = false;
            show("edges.html");

            // A deep page (built by script) still has its text indexed.
            js("(() => { let el = document.body; for (let i = 0; i < 8000; i++) { const c = document.createElement('i'); c.style.display = 'contents'; el.appendChild(c); el = c; } })()");

            // A closed <details> shows its summary only; an open one all.
            let n = picks.count;
            dragAcross("[data-t=summary]", "Summary", "[data-t=tail]", "Tail");
            tryVerify(() => picks.count === n + 1, 3000, "picked across the closed details");
            compare(lastPick().quote, "Summary Open summary Inside open Tail", "closed details: no hidden text in the quote");
            js("document.querySelector('[data-t=closed]').open = true");
            n = picks.count;
            dragAcross("[data-t=summary]", "Summary", "[data-t=tail]", "Tail");
            tryVerify(() => picks.count === n + 1, 3000, "picked across the open details");
            compare(lastPick().quote, "Summary Inside secret Open summary Inside open Tail", "open details: all its text");
            js("document.querySelector('[data-t=closed]').open = false");

            // Old notes: across a <script> and <style>, and cut to the
            // bound. Both read as the page does, quoted with no spaces.
            js("(() => { for (const t of ['long1', 'long2']) document.querySelector('[data-t=' + t + ']').textContent = (t + ' ').repeat(100); })()");
            const spans = oldNote("span", 2, "[data-t=before]", "Before", "[data-t=after]", "After", "BeforeAfter");
            const joined = ("long1 ".repeat(100).trim() + "long2 ".repeat(100).trim());
            compare(joined.length > 1000, true);
            const cut = oldNote("cut", 3, "[data-t=long1]", "long1", "[data-t=long2]", "long2 ".repeat(100).trim(), joined.slice(0, 1000));
            // Cut or changed, not both: a quote that is not the text.
            const other = oldNote("other", 4, "[data-t=before]", "Before", "[data-t=after]", "After", "BeforeMore");
            page.notes = [spans, cut, other];
            tryVerify(() => page.placement.span, 5000, "placed the note across a script and style");
            tryVerify(() => page.placement.cut, 5000, "placed the note cut to the bound");
            compare(page.unplaced, ["other"]);
            page.notes = [];
        }
        function test_8_background() {
            page.notes = [];
            page.exploring = false;
            show("background.html");
            picks.clear();
            dismisses.clear();

            // html (below body) and body (beside the box): no anchor, a
            // dismiss each.
            for (const [what, x, y] of [["html", 700, 340], ["body", 700, 200]]) {
                compare(js("document.elementFromPoint(" + x + ", " + y + ").localName"), what, "the point is on " + what);
                const n = dismisses.count;
                mouseClick(page.view, x, y);
                tryVerify(() => dismisses.count === n + 1, 3000, "a click on " + what + " dismisses");
            }
            wait(300);
            compare(picks.count, 0, "a click on the background picks nothing");

            // A wrapper as wide as the page is an element like any other.
            click(rectOf("#wrap"));
            tryVerify(() => picks.count === 1, 3000, "the wrapper is picked");
            compare(lastPick().selector, "#wrap");
            compare(dismisses.count, 2, "and does not dismiss");

            // A drag that starts on the background is still a text anchor.
            const t = textRects("#box", "Box text");
            const y = t.first[1] + t.first[3] / 2;
            mousePress(page.view, 700, y, Qt.LeftButton);
            for (let i = 1; i <= 5; i++)
                mouseMove(page.view, 700 + (t.first[0] + 1 - 700) * i / 5, y, -1, Qt.LeftButton);
            mouseRelease(page.view, t.first[0] + 1, y, Qt.LeftButton);
            tryVerify(() => picks.count === 2, 3000, "the drag picked text");
            compare(lastPick().kind, "text");
            compare(lastPick().quote, "Box text");
            wait(300);
            compare(dismisses.count, 2, "the click that ends the drag does not dismiss");

            // Saved notes on html and body (made before this) are placed
            // and their pins open them.
            const saved = (id, n, selector) => ({
                    id,
                    n,
                    kind: "element",
                    note: "on " + selector,
                    selector,
                    tag: selector,
                    excerpt: "",
                    box: [0, 0, 0, 0]
                });
            page.notes = [saved("root", 1, "html"), saved("body", 2, "body")];
            tryVerify(() => page.placement.root && page.placement.body, 3000, "placed on html and body");
            compare(page.unplaced.length, 0);
            pins.clear();
            for (const id of ["root", "body"]) {
                const r = page.placement[id];
                const n = pins.count;
                mouseClick(page.view, Math.min(r.x + r.width, top.width - 10), r.y + 3);
                tryVerify(() => pins.count === n + 1, 3000, "the pin on " + id + " was clicked");
                compare(pins.signalArguments[n][0], id);
            }
            compare(picks.count, 2, "a pin click is not a pick");
            compare(dismisses.count, 2, "nor a dismiss");
            page.notes = [];
        }

        function lastAnswer() {
            return answers.signalArguments[answers.count - 1][0];
        }

        function test_9_questions() {
            page.notes = [];
            page.exploring = false;
            show("questions.html");
            picks.clear();
            answers.clear();

            // A radio in a question: the page has the click, and it is the
            // question's answer.
            click(rectOf("#tabs"));
            tryVerify(() => answers.count === 1, 3000, "the pick is an answer");
            compare(lastAnswer().question, "layout");
            compare(lastAnswer().label, "Which layout?");
            compare(JSON.stringify(lastAnswer().values), '["tabs"]');
            compare(js("document.getElementById('tabs').checked"), true);
            compare(js("window.pageClicks"), 1, "the page saw the click");
            // Its label too; the answer is the question's whole answer.
            click(rectOf("#l-one"));
            tryVerify(() => answers.count === 2, 3000, "the label's pick is an answer");
            compare(JSON.stringify(lastAnswer().values), '["one page"]');
            compare(picks.count, 0, "neither pinned a note");

            // The legend is no control: it pins a note.
            click(rectOf("#legend"));
            tryVerify(() => picks.count === 1, 3000, "the legend is picked");
            compare(lastPick().selector, "#legend");

            // Checkboxes: a value, else the label; the group's aria-label.
            click(rectOf("#dark"));
            click(rectOf("#wide"));
            tryVerify(() => answers.count === 4, 3000, "both boxes answer");
            compare(lastAnswer().question, "extras");
            compare(lastAnswer().label, "Extras");
            compare(JSON.stringify(lastAnswer().values), '["Dark mode","wide"]');

            // Typing in a text field answers once the user pauses, with
            // the field still focused (as when they go to the agent window).
            click(rectOf("#name"));
            for (const c of "Del")
                keyClick(c);
            tryVerify(() => answers.count === 5, 3000, "typing answers after a pause");
            compare(lastAnswer().question, "naming");
            compare(lastAnswer().label, "Rename it");
            compare(JSON.stringify(lastAnswer().values), '["Del"]');
            compare(js("document.activeElement.id"), "name", "the field kept focus");
            wait(800);
            compare(answers.count, 5, "one answer for the pause");

            // The page changing a control itself is no answer.
            js("window.cheat()");
            wait(300);
            compare(answers.count, 5, "the page's own change is not an answer");

            // Back after a reload: the unsent answers in the controls, no
            // pin; one whose question is gone is unplaced.
            const answer = (id, n, question, values) => ({
                    id,
                    n,
                    kind: "answer",
                    question,
                    label: question,
                    values
                });
            page.notes = [answer("a1", 1, "layout", ["tabs"]), answer("a2", 2, "extras", ["wide"]), answer("a3", 3, "naming", ["Delete account"]), answer("a4", 4, "gone", ["x"])];
            show("questions.html");
            tryVerify(() => js("document.getElementById('tabs').checked") === true, 3000, "the radio is back");
            compare(js("document.getElementById('one').checked"), false);
            compare(js("document.getElementById('wide').checked"), true);
            compare(js("document.getElementById('dark').checked"), false);
            compare(js("document.getElementById('name').value"), "Delete account");
            tryVerify(() => page.unplaced.indexOf("a4") >= 0, 3000, "the gone question's answer is unplaced");
            compare(page.unplaced.length, 1);
            verify(!page.placement.a1, "an answer has no pin");
            page.notes = [];
        }

        function test_10_revision_blocks() {
            page.notes = [];
            page.rev = 3;
            page.showChanges = true;
            show("questions.html");
            tryVerify(() => page.changeCount === 1, 3000, "one block marked with rev 3");
            page.rev = 4;
            tryVerify(() => page.changeCount === 0, 3000, "none with rev 4");
            page.rev = 2;
            tryVerify(() => page.changeCount === 1, 3000, "one with rev 2");
            page.rev = 0;
            page.showChanges = false;
            tryVerify(() => page.changeCount === 0, 3000, "none without a revision");
        }

        function test_11_crop() {
            page.notes = [];
            show("questions.html");
            let shot = null;
            page.crop(Qt.rect(10, 10, 60, 30), s => shot = s);
            tryVerify(() => shot !== null, 5000, "cropped");
            verify(shot.startsWith("iVBORw0KGgo"), "a PNG: " + shot.slice(0, 20));
            const image = Qt.createQmlObject('import QtQuick; Image {}', top);
            image.source = "data:image/png;base64," + shot;
            tryVerify(() => image.status === Image.Ready, 3000, "the PNG reads");
            verify(image.sourceSize.width >= 60 && image.sourceSize.height >= 30, "the size of the rect: " + image.sourceSize);
            image.destroy();
            // Nothing of it in view: nothing.
            let none = null;
            page.crop(Qt.rect(-200, -200, 50, 50), s => none = s);
            tryVerify(() => none === "", 3000, "nothing for a rect out of view");
        }
    }
}
