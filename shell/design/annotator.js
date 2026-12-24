// The annotator (#129): pins notes to a design. DesignPage injects it into
// the page's main frame in WebEngineScript.ApplicationWorld, an isolated
// world: it shares the page's DOM but none of its JavaScript (its globals,
// prototypes and QWebChannel are its own), and the WebChannel to QML is
// bound to this world only, so the page never sees `qt`.
//
// It runs at DocumentCreation, before any of the page's scripts, so its
// listeners on `window` (capture phase) come first: in Annotate mode they
// take every pointer event, and the page's own handlers never see them.
// Only trusted events count (`isTrusted`: the user's own input, never one
// the page dispatched), so nothing the page does can pick an anchor; a
// note is only made when the user writes it in the QML card and saves.
//
// To QML (the `strata` object on the channel):
//   pick(json)   a click (element anchor) or a drag (text anchor) in
//                Annotate mode: the anchor's fields, and `rect`, where it
//                is in the viewport (CSS px).
//   dismiss()    a click on the page's background (the html or body
//                element itself) in Annotate mode: no anchor, it closes
//                the card. Notes on the whole page go in the reply.
//   pin(id)      a click on a note's pin.
//   place(json)  where each note is now: {rects: {id: [x, y, w, h]}
//                (viewport, CSS px), unplaced: [id], changes: n (the
//                blocks marked with the current revision)}; sent when it
//                changes.
//   answer(json) the user changed a control in a question (#132):
//                {question, label, values}, the question's whole answer
//                now (no values: none).
// From QML (properties): `exploring`, `notes` (JSON: the notes to show,
// each with `id`, `n` (its number, 0 for the one being written) and its
// anchor fields; answers too, which have no pin), `color` and `ink`, the
// marks' and the pins' text's, `rev`, the design's revision, and
// `changes`, whether to outline the blocks marked with it.
//
// Questions (#132). Controls the agent marks `data-strata-question` (on a
// control, or on an element holding them: a fieldset) take clicks in
// Annotate mode too: a click on a form control or a label inside a
// question reaches the page, anything else in it pins a note as usual.
// Each change the user makes (a trusted `change` event: a pick, or a text
// field left) sends the question's answer, and so does typing in a text
// field, once the user pauses or the page loses focus (moving to the
// agent window blurs no field, so `change` alone would miss it); nothing
// the page does can. The
// unsent answers are put back into the controls once per page load, so a
// reload or a revision shows what the user picked.
//
// Revisions (#132). With `changes` on, the blocks marked
// `data-strata-revision` with the current revision are outlined.
(() => {
    "use strict";

    // Bounds of design.note.add (docs/protocol.md): page text is cut there,
    // and only this much is read.
    const EXCERPT = 200;
    const CONTEXT = 40;
    // design.answer.set's: a question's key and label, its values.
    const QUESTION = 200;
    const VALUE = 1000;
    const VALUES = 50;

    // A move past this many pixels between press and release is a drag.
    const DRAG = 4;

    let bridge = null;
    let exploring = true; // until QML says otherwise
    let color = "#cba6f7";
    let ink = "#1e1e2e";
    let notes = [];
    let rev = 0;
    let showChanges = false;
    // The unsent answers were put back into this page's controls.
    let restored = false;

    // Text as the notes keep it: no control or bidi formatting characters
    // (strata-core drops them), whitespace runs as one space.
    const DROP = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g;
    const norm = s => String(s ?? "").replace(DROP, "").replace(/\s+/g, " ").trim();
    const isSpace = c => /\s/.test(c);
    const isDropped = c => /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/.test(c) && !isSpace(c);

    // --- The layer: highlights and pins, in a closed shadow root ---------

    let host = null;
    let shadow = null;
    let layer = null;

    function makeLayer() {
        host = document.createElement("div");
        // Inline !important beats anything the page's stylesheets say.
        host.setAttribute("style", "all: initial !important; display: block !important; position: absolute !important; left: 0 !important; top: 0 !important; width: 0 !important; height: 0 !important; overflow: visible !important; margin: 0 !important; padding: 0 !important; border: 0 !important; transform: none !important; z-index: 2147483647 !important; pointer-events: none !important; visibility: visible !important; opacity: 1 !important; contain: none !important;");
        shadow = host.attachShadow({
            mode: "closed"
        });
        const style = document.createElement("style");
        // Sizes in the page's CSS pixels (Theme's are QML's), and the
        // colours from QML (`--c`, `--ink`).
        style.textContent = `
            :host { all: initial; }
            div { --pin: 20px; --corner: 3px; --line: 2px; }
            .mark { position: absolute; pointer-events: none; box-sizing: border-box; }
            .element, .hover { border-radius: var(--corner); }
            .element { border: var(--line) solid var(--c); box-shadow: 0 0 0 calc(var(--line) + 1px) color-mix(in srgb, var(--c) 25%, transparent); }
            .text { background: color-mix(in srgb, var(--c) 28%, transparent); border-bottom: var(--line) solid var(--c); }
            .draft.element { border-style: dashed; }
            .hover { border: 1px dashed var(--c); }
            .pin { position: absolute; pointer-events: auto; cursor: pointer; box-sizing: border-box;
                   width: var(--pin); height: var(--pin); margin: calc(var(--pin) / -2) 0 0 calc(var(--pin) / -2);
                   border-radius: calc(var(--pin) / 2); background: var(--c); color: var(--ink);
                   font: 600 calc(var(--pin) * 0.55) / var(--pin) system-ui, sans-serif;
                   text-align: center; box-shadow: 0 1px 4px rgba(0, 0, 0, 0.35); user-select: none; }
            .draft.pin { cursor: default; }
            .changed { border: var(--line) dashed var(--c); border-radius: var(--corner); }
            .changed-tag { position: absolute; pointer-events: none; padding: 0 5px; border-radius: var(--corner);
                           background: var(--c); color: var(--ink); font: 600 10px / 16px system-ui, sans-serif;
                           transform: translateY(-100%); white-space: nowrap; }
        `;
        shadow.appendChild(style);
        layer = document.createElement("div");
        shadow.appendChild(layer);
    }

    // The page may remove the layer; put it back.
    function attachLayer() {
        const root = document.documentElement;
        if (!root)
            return false;
        if (!host)
            makeLayer();
        if (host.parentNode !== root || root.lastElementChild !== host)
            root.appendChild(host);
        return true;
    }

    // --- Selectors -------------------------------------------------------

    function count(selector) {
        try {
            return document.querySelectorAll(selector).length;
        } catch (e) {
            return -1;
        }
    }

    function uniqueId(el) {
        return el.id && count("#" + CSS.escape(el.id)) === 1;
    }

    function classPart(el) {
        const names = typeof el.className === "string" ? el.className.split(/\s+/).filter(c => c !== "") : [];
        return names.slice(0, 3).map(c => "." + CSS.escape(c)).join("");
    }

    function tagOf(el) {
        return CSS.escape(el.localName);
    }

    // One step of a path: the tag and classes, and :nth-of-type when its
    // parent has another child they match.
    function step(el) {
        const base = tagOf(el) + classPart(el);
        const parent = el.parentElement;
        if (!parent)
            return base;
        const same = Array.prototype.filter.call(parent.children, c => c.localName === el.localName);
        const alike = classPart(el) === "" ? same : same.filter(c => c.matches(base));
        if (alike.length <= 1)
            return base;
        return base + ":nth-of-type(" + (same.indexOf(el) + 1) + ")";
    }

    // A selector that matches `el` and nothing else: its id; else its tag
    // and classes; else a path of steps up to the nearest ancestor with an
    // id (or the root); else a path of :nth-of-type all the way up.
    function selectorFor(el) {
        if (el === document.documentElement)
            return "html";
        if (el === document.body)
            return "body";
        const matchesOnly = s => count(s) === 1 && document.querySelector(s) === el;
        if (uniqueId(el))
            return "#" + CSS.escape(el.id);
        const own = tagOf(el) + classPart(el);
        if (classPart(el) !== "" && matchesOnly(own))
            return own;
        const parts = [];
        for (let e = el; e; e = e.parentElement) {
            if (e !== el && uniqueId(e)) {
                parts.unshift("#" + CSS.escape(e.id));
                break;
            }
            if (e === document.body || e === document.documentElement) {
                parts.unshift(e.localName);
                break;
            }
            parts.unshift(step(e));
            // The shortest tail that is unique already will do.
            const tail = parts.join(" > ");
            if (matchesOnly(tail))
                return tail;
        }
        const path = parts.join(" > ");
        if (matchesOnly(path))
            return path;
        const full = [];
        for (let e = el; e && e !== document.documentElement; e = e.parentElement) {
            const parent = e.parentElement;
            const same = parent ? Array.prototype.filter.call(parent.children, c => c.localName === e.localName) : [e];
            full.unshift(tagOf(e) + ":nth-of-type(" + (same.indexOf(e) + 1) + ")");
        }
        full.unshift("html");
        return full.join(" > ");
    }

    function only(selector) {
        try {
            const all = document.querySelectorAll(selector);
            return all.length === 1 ? all[0] : null;
        } catch (e) {
            return null;
        }
    }

    // --- Text ------------------------------------------------------------

    const SKIP = new Set(["script", "style", "noscript", "template", "head", "title"]);

    // Form controls: their text (a <select>'s shown option, a button's
    // label) is apart from the text around them, whatever their display.
    const CONTROLS = new Set(["input", "select", "textarea", "button"]);

    // Whether an element's start and end separate the text on either side
    // as the page shows it: a block, a table cell or row, a list item, a
    // flex or grid box (anything but an inline, contents or ruby box), a
    // <br>, or a form control.
    function separates(el, style) {
        return el.localName === "br" || CONTROLS.has(el.localName) || !/^(inline|contents|ruby|math)/.test(style.display);
    }

    // A <select> that shows one option (a drop-down): only that option's
    // text is on the page.
    function shownOptions(el) {
        if (el.localName !== "select" || el.multiple || el.size > 1)
            return null;
        const option = el.selectedIndex >= 0 ? el.options[el.selectedIndex] : null;
        return option ? [option] : [];
    }

    // What of an element's children is on the page: all of them, but for
    // a closed <details>, which shows only its <summary>.
    function shownChildren(el) {
        if (el.localName !== "details" || el.open)
            return el.childNodes;
        const summary = Array.from(el.children).find(c => c.localName === "summary");
        return summary ? [summary] : [];
    }

    // The page's text in document order as it reads (norm): the text the
    // user can see, and a space between elements the page shows apart
    // (separates), as between words. With where each of its characters
    // came from: `text`, the text nodes in it, and for each node `at[i]`,
    // the index in `text` of its i-th character (and of its end). Text in
    // a `display: none` subtree, under `visibility: hidden`, or in a
    // drop-down's other options is not in it.
    function textIndex() {
        const nodes = [];
        const ats = [];
        let text = "";
        let space = true; // drop leading whitespace
        const root = document.body ?? document.documentElement;
        if (!root)
            return {
                text,
                nodes,
                ats
            };
        const gap = () => {
            if (!space)
                text += " ";
            space = true;
        };
        const addText = node => {
            const data = node.data;
            const at = new Array(data.length + 1);
            for (let i = 0; i < data.length; i++) {
                at[i] = text.length;
                const c = data[i];
                if (isSpace(c)) {
                    gap();
                } else if (!isDropped(c)) {
                    text += c;
                    space = false;
                }
            }
            at[data.length] = text.length;
            nodes.push(node);
            ats.push(at);
        };
        // Iterative, as the page's depth is its own: an entry is a node
        // with whether its parent's text shows, or GAP, for the end of an
        // element that separates.
        const GAP = null;
        const stack = [[root, true]];
        while (stack.length > 0) {
            const entry = stack.pop();
            if (entry === GAP) {
                gap();
                continue;
            }
            const [node, shown] = entry;
            if (node.nodeType === Node.TEXT_NODE) {
                if (shown)
                    addText(node);
                continue;
            }
            if (node.nodeType !== Node.ELEMENT_NODE || SKIP.has(node.localName))
                continue;
            const style = getComputedStyle(node);
            if (style.display === "none")
                continue;
            const apart = node !== root && separates(node, style);
            if (apart) {
                gap();
                stack.push(GAP);
            }
            const visible = style.visibility === "visible";
            const children = Array.from(shownOptions(node) ?? shownChildren(node));
            for (let i = children.length - 1; i >= 0; i--)
                stack.push([children[i], visible]);
        }
        return {
            text,
            nodes,
            ats
        };
    }

    // Where a DOM boundary point falls in the index.
    function indexAt(index, container, offset) {
        if (container.nodeType === Node.TEXT_NODE) {
            const i = index.nodes.indexOf(container);
            if (i >= 0)
                return index.ats[i][Math.min(offset, container.data.length)];
        }
        const point = document.createRange();
        try {
            point.setStart(container, offset);
        } catch (e) {
            return -1;
        }
        // The first text node at or after the point.
        for (let i = 0; i < index.nodes.length; i++)
            if (point.comparePoint(index.nodes[i], 0) >= 0)
                return index.ats[i][0];
        return index.text.length;
    }

    // The DOM point of an index position, `[text node, offset]`: before the
    // character at `pos` (a start), or after the one before it (an end).
    function pointAt(index, pos, end) {
        for (let i = 0; i < index.nodes.length; i++) {
            const at = index.ats[i];
            const length = at.length - 1;
            if (end) {
                for (let k = 1; k <= length; k++)
                    if (at[k - 1] < pos && at[k] >= pos)
                        return [index.nodes[i], k];
            } else {
                for (let k = 0; k < length; k++)
                    if (at[k] >= pos)
                        return [index.nodes[i], k];
            }
        }
        return null;
    }

    function rangeOf(index, start, end) {
        const a = pointAt(index, start, false);
        const b = pointAt(index, end, true);
        if (!a || !b)
            return null;
        const range = document.createRange();
        try {
            range.setStart(a[0], a[1]);
            range.setEnd(b[0], b[1]);
        } catch (e) {
            return null;
        }
        return range;
    }

    // `[selector, offset]` for a boundary: the element holding it and how
    // many characters of its textContent come before it.
    function endpoint(container, offset) {
        let el = container.nodeType === Node.ELEMENT_NODE ? container : container.parentElement;
        if (!el)
            return null;
        let before = 0;
        const point = document.createRange();
        point.setStart(container, offset);
        const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
            if (node === container) {
                before += offset;
                break;
            }
            if (point.comparePoint(node, 0) >= 0)
                break;
            before += node.data.length;
        }
        return [selectorFor(el), before];
    }

    // The DOM point `[selector, offset]` names, if its selector matches one
    // element and the offset is inside its text.
    function fromEndpoint(end) {
        if (!Array.isArray(end) || typeof end[0] !== "string" || typeof end[1] !== "number")
            return null;
        const el = only(end[0]);
        if (!el)
            return null;
        let left = end[1];
        const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
        let last = null;
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
            if (left <= node.data.length)
                return [node, left];
            left -= node.data.length;
            last = node;
        }
        return left === 0 && last ? [last, last.data.length] : null;
    }

    function elementText(el) {
        let text = el.innerText ?? el.textContent ?? "";
        if (norm(text) === "")
            text = el.value ?? el.getAttribute("aria-label") ?? el.getAttribute("alt") ?? el.getAttribute("title") ?? "";
        return norm(typeof text === "string" ? text : "");
    }

    // --- Anchors from the user's input -----------------------------------

    function viewportRect(r) {
        return [r.left, r.top, r.width, r.height];
    }

    function elementAnchor(el) {
        const r = el.getBoundingClientRect();
        return {
            kind: "element",
            selector: selectorFor(el),
            tag: el.localName,
            excerpt: elementText(el).slice(0, EXCERPT * 2),
            box: [r.left + window.scrollX, r.top + window.scrollY, r.width, r.height].map(Math.round),
            rect: viewportRect(r)
        };
    }

    function textAnchor(range) {
        const index = textIndex();
        let s = indexAt(index, range.startContainer, range.startOffset);
        let e = indexAt(index, range.endContainer, range.endOffset);
        if (s < 0 || e < 0 || e <= s)
            return null;
        while (s < e && index.text[s] === " ")
            s++;
        while (e > s && index.text[e - 1] === " ")
            e--;
        if (e <= s)
            return null;
        const start = endpoint(range.startContainer, range.startOffset);
        const end = endpoint(range.endContainer, range.endOffset);
        if (!start || !end)
            return null;
        return {
            kind: "text",
            quote: index.text.slice(s, e),
            prefix: index.text.slice(Math.max(0, s - CONTEXT), s),
            suffix: index.text.slice(e, e + CONTEXT),
            start,
            end,
            rect: viewportRect(range.getBoundingClientRect())
        };
    }

    // --- Re-anchoring ----------------------------------------------------

    // The element a note is on: by its selector, if that still matches one
    // element whose text still has the excerpt; else the element of its tag
    // whose text has the excerpt and least else.
    function locateElement(note) {
        const excerpt = norm(note.excerpt);
        const el = only(note.selector);
        if (el && (excerpt === "" || elementText(el).includes(excerpt)))
            return el;
        if (excerpt === "" || typeof note.tag !== "string")
            return null;
        let best = null;
        let bestLength = Infinity;
        let all;
        try {
            all = document.getElementsByTagName(note.tag);
        } catch (e) {
            return null;
        }
        for (const candidate of all) {
            const text = elementText(candidate);
            if (text.includes(excerpt) && text.length < bestLength) {
                best = candidate;
                bestLength = text.length;
            }
        }
        return best;
    }

    // How many characters `a` ends with that `b` ends with.
    function commonTail(a, b) {
        let n = 0;
        while (n < a.length && n < b.length && a[a.length - 1 - n] === b[b.length - 1 - n])
            n++;
        return n;
    }

    function commonHead(a, b) {
        let n = 0;
        while (n < a.length && n < b.length && a[n] === b[n])
            n++;
        return n;
    }

    // The text a note is on: an occurrence of its quote, the one whose
    // surroundings best match its prefix and suffix; of those that match
    // as well as any, the one its endpoints still hold, if they do (a
    // quote that moved to a paragraph the old selector now names is not
    // taken for one that stayed put). With no occurrence, the text between
    // its endpoints, if that is its quote but for whitespace: a note
    // quoted before the index had a space between elements and left
    // hidden text out (#161) reads "Other stuffMisc" where the index now
    // has "Other stuff Misc".
    function locateText(note, index) {
        const quote = norm(note.quote);
        if (quote === "")
            return null;
        const prefix = typeof note.prefix === "string" ? note.prefix.replace(/\s+/g, " ") : "";
        const suffix = typeof note.suffix === "string" ? note.suffix.replace(/\s+/g, " ") : "";
        let held = -1;
        const a = fromEndpoint(note.start);
        const b = fromEndpoint(note.end);
        if (a && b) {
            const s = indexAt(index, a[0], a[1]);
            const e = indexAt(index, b[0], b[1]);
            if (s >= 0 && e > s)
                held = index.text.indexOf(quote, s);
            if (held < 0 || held + quote.length > e)
                held = -1;
        }
        let best = -1;
        let bestScore = -1;
        for (let at = index.text.indexOf(quote); at >= 0; at = index.text.indexOf(quote, at + 1)) {
            const before = index.text.slice(Math.max(0, at - prefix.length - 1), at);
            const after = index.text.slice(at + quote.length, at + quote.length + suffix.length + 1);
            const score = commonTail(before.trimEnd(), prefix.trimEnd()) + commonHead(after.trimStart(), suffix.trimStart());
            if (score > bestScore || (score === bestScore && at === held)) {
                best = at;
                bestScore = score;
            }
        }
        if (best >= 0)
            return rangeOf(index, best, best + quote.length);
        return a && b ? heldRange(index, a, b, quote, String(note.quote).length >= 1000) : null;
    }

    // Text as compared with an old quote: nothing but its visible
    // characters.
    const squash = s => String(s ?? "").replace(DROP, "").replace(/\s+/g, "");

    // Whether the range from DOM point `a` to `b` reads as `want` (squashed)
    // in the DOM, as a quote taken before the index left out hidden text
    // (#161) did: all its text, or all but that of a <script>, <style> and
    // the like.
    function quotedBefore(a, b, want) {
        const range = document.createRange();
        try {
            range.setStart(a[0], a[1]);
            range.setEnd(b[0], b[1]);
        } catch (e) {
            return false;
        }
        if (squash(range.toString()) === want)
            return true;
        const copy = document.createElement("div");
        copy.appendChild(range.cloneContents());
        for (const el of copy.querySelectorAll(Array.from(SKIP).join(",")))
            el.remove();
        return squash(copy.textContent) === want;
    }

    // The text from DOM point `a` to `b`, as a quote's range is (its
    // visible text, without the spaces at its ends), if it is `quote` but
    // for whitespace. Compared as the index has it (not Range.toString(),
    // which has the text of a <script> or <style> in the range). A quote
    // `cut` short (to the bound DesignPage keeps) need only begin it: the
    // range is then the quote's part of the text.
    function heldRange(index, a, b, quote, cut) {
        let s = indexAt(index, a[0], a[1]);
        let e = indexAt(index, b[0], b[1]);
        if (s < 0 || e <= s)
            return null;
        while (s < e && index.text[s] === " ")
            s++;
        while (e > s && index.text[e - 1] === " ")
            e--;
        if (e <= s)
            return null;
        const want = squash(quote);
        const have = squash(index.text.slice(s, e));
        if (want === "")
            return null;
        if (have !== want && !quotedBefore(a, b, want)) {
            if (!cut || !have.startsWith(want))
                return null;
            // End after the last character of the quote.
            let n = 0;
            let at = s;
            while (at < e && n < want.length)
                if (index.text[at++] !== " ")
                    n++;
            e = at;
        }
        return rangeOf(index, s, e);
    }

    // --- Drawing ---------------------------------------------------------

    // --- Questions (#132) -------------------------------------------------

    const CONTROL = "input, select, textarea";
    // Inputs that are not answers.
    const SKIPPED = new Set(["hidden", "password", "file", "submit", "reset", "button", "image"]);

    const questionOf = el => el instanceof Element ? el.closest("[data-strata-question]") : null;

    // The question `key` names, or null.
    function findQuestion(key) {
        for (const q of document.querySelectorAll("[data-strata-question]"))
            if (norm(q.getAttribute("data-strata-question")).slice(0, QUESTION) === key)
                return q;
        return null;
    }

    // An event on a control (or a label) inside a question: the page has
    // it, in Annotate mode too.
    function inControl(e) {
        const target = e.target instanceof Element ? e.target : null;
        const q = questionOf(target);
        if (!q)
            return false;
        const hit = target.closest(CONTROL + ", label, option");
        return hit !== null && q.contains(hit);
    }

    function controlsOf(q) {
        const all = q.matches(CONTROL) ? [q] : Array.from(q.querySelectorAll(CONTROL));
        return all.filter(c => !c.disabled && !(c instanceof HTMLInputElement && SKIPPED.has(c.type)));
    }

    // A control's label: its <label>s, else its aria-label.
    function labelText(c) {
        const labels = c.labels ? Array.from(c.labels).map(l => norm(l.textContent)).filter(t => t) : [];
        return labels.length ? labels.join(" ") : norm(c.getAttribute("aria-label"));
    }

    // What a question is called: its legend, its aria-label, a lone
    // control's label; else its key.
    function questionLabel(q, key) {
        const legend = q.matches("fieldset") ? q.querySelector(":scope > legend") : null;
        const text = legend ? norm(legend.textContent) : norm(q.getAttribute("aria-label")) || (q.matches(CONTROL) ? labelText(q) : "");
        return (text || key).slice(0, QUESTION);
    }

    // A checkbox's or radio's value: its value attribute, else its label.
    const choiceValue = c => c.hasAttribute("value") ? c.value : labelText(c) || "on";
    const optionValue = o => o.hasAttribute("value") ? o.value : norm(o.text);
    const isChoice = c => c instanceof HTMLInputElement && (c.type === "radio" || c.type === "checkbox");

    // The question's answer as the controls have it now.
    function answerOf(q) {
        const key = norm(q.getAttribute("data-strata-question")).slice(0, QUESTION);
        const values = [];
        for (const c of controlsOf(q)) {
            if (isChoice(c)) {
                if (c.checked)
                    values.push(choiceValue(c));
            } else if (c instanceof HTMLSelectElement) {
                for (const o of c.selectedOptions)
                    values.push(optionValue(o));
            } else {
                const v = String(c.value ?? "").trim();
                if (v !== "")
                    values.push(v);
            }
        }
        return {
            question: key,
            label: questionLabel(q, key),
            values: values.map(v => String(v).slice(0, VALUE)).filter(v => v.trim() !== "").slice(0, VALUES)
        };
    }

    // The unsent answers put back into the page's controls, once a load;
    // not into the one the user is in.
    function restoreAnswers() {
        if (restored || document.readyState === "loading")
            return;
        restored = true;
        for (const note of notes) {
            if (note.kind !== "answer" || !Array.isArray(note.values))
                continue;
            const q = findQuestion(note.question);
            if (!q || q.contains(document.activeElement))
                continue;
            const values = note.values.map(String);
            const texts = [];
            for (const c of controlsOf(q)) {
                if (isChoice(c))
                    c.checked = values.includes(choiceValue(c));
                else if (c instanceof HTMLSelectElement)
                    for (const o of c.options)
                        o.selected = values.includes(optionValue(o));
                else
                    texts.push(c);
            }
            // Text goes back only where it can only have come from.
            if (texts.length === 1 && controlsOf(q).length === 1)
                texts[0].value = values.join("\n");
        }
    }

    // --- Revisions (#132) ------------------------------------------------

    function changedBlocks() {
        if (!(rev > 0))
            return [];
        return Array.from(document.querySelectorAll('[data-strata-revision="' + rev + '"]'));
    }

    // What each note is on now: an element or a range, or null.
    let anchors = new Map();
    let lastPlaced = "";

    function locate() {
        anchors = new Map();
        let index = null;
        for (const note of notes) {
            let target = null;
            try {
                if (note.kind === "element") {
                    target = locateElement(note);
                } else if (note.kind === "text") {
                    index = index ?? textIndex();
                    target = locateText(note, index);
                } else if (note.kind === "answer") {
                    target = findQuestion(String(note.question ?? ""));
                }
            } catch (e) {
                target = null;
            }
            anchors.set(note.id, target);
        }
    }

    function rectsOf(target) {
        if (!target)
            return [];
        if (target instanceof Range)
            return Array.prototype.filter.call(target.getClientRects(), r => r.width > 0 && r.height > 0);
        return [target.getBoundingClientRect()];
    }

    function isConnected(target) {
        if (!target)
            return true;
        if (target instanceof Range)
            return target.startContainer.isConnected && target.endContainer.isConnected;
        return target.isConnected;
    }

    let hovered = null;

    // The page's background: the html and body elements themselves, never
    // anchors (a click there dismisses). Only these: a wrapper as big as
    // the page is still an element of the design.
    const isBackground = el => el === document.documentElement || el === document.body;

    function render() {
        if (!attachLayer())
            return;
        const origin = host.getBoundingClientRect();
        const marks = document.createDocumentFragment();
        const box = (r, cls) => {
            const d = document.createElement("div");
            d.className = "mark " + cls;
            d.style.left = r.left - origin.left + "px";
            d.style.top = r.top - origin.top + "px";
            d.style.width = r.width + "px";
            d.style.height = r.height + "px";
            marks.appendChild(d);
        };
        const rects = {};
        const unplaced = [];
        for (const note of notes) {
            const target = anchors.get(note.id);
            const all = rectsOf(target);
            if (!target) {
                unplaced.push(note.id);
                continue;
            }
            // An answer shows in its controls, not as a pin.
            if (note.kind === "answer")
                continue;
            const whole = target.getBoundingClientRect();
            rects[note.id] = viewportRect(whole).map(v => Math.round(v * 10) / 10);
            const draft = note.n === 0 ? " draft" : "";
            for (const r of all)
                box(r, note.kind + draft);
            const first = all[0] ?? whole;
            const pin = document.createElement("div");
            pin.className = "pin" + draft;
            pin.dataset.id = note.id;
            pin.textContent = note.n === 0 ? "•" : String(note.n);
            // At the anchor's corner, kept inside the page's width (a pin
            // on a full-width element would be cut off).
            const half = 10; // half of --pin
            const width = document.documentElement.clientWidth;
            const x = Math.max(half, Math.min(note.kind === "text" ? first.left : whole.right, width - half));
            pin.style.left = x - origin.left + "px";
            pin.style.top = (note.kind === "text" ? first.top : whole.top) - origin.top + "px";
            marks.appendChild(pin);
        }
        const changed = changedBlocks();
        if (showChanges)
            for (const el of changed) {
                const r = el.getBoundingClientRect();
                if (r.width <= 0 && r.height <= 0)
                    continue;
                box(r, "changed");
                const tag = document.createElement("div");
                tag.className = "changed-tag";
                tag.textContent = "rev " + rev;
                tag.style.left = r.left - origin.left + "px";
                tag.style.top = r.top - origin.top + "px";
                marks.appendChild(tag);
            }
        if (hovered && hovered.isConnected && !exploring)
            box(hovered.getBoundingClientRect(), "hover");
        layer.style.setProperty("--c", color);
        layer.style.setProperty("--ink", ink);
        layer.replaceChildren(marks);
        const placed = JSON.stringify({
            rects,
            unplaced,
            changes: changed.length
        });
        if (bridge && placed !== lastPlaced) {
            lastPlaced = placed;
            bridge.place(placed);
        }
    }

    let frame = 0;
    function scheduleRender() {
        if (!frame)
            frame = requestAnimationFrame(() => {
                frame = 0;
                // An anchor the page took out of the document is found
                // again.
                for (const target of anchors.values())
                    if (!isConnected(target)) {
                        locate();
                        break;
                    }
                render();
            });
    }

    let relocating = 0;
    function scheduleLocate() {
        if (!relocating)
            relocating = setTimeout(() => {
                relocating = 0;
                locate();
                scheduleRender();
            }, 120);
    }

    function setNotes(json) {
        let list = [];
        try {
            list = JSON.parse(json);
        } catch (e) {
            list = [];
        }
        notes = Array.isArray(list) ? list.filter(n => n && typeof n.id === "string") : [];
        if (document.readyState !== "loading") {
            restoreAnswers();
            locate();
            scheduleRender();
        }
    }

    // --- Input -----------------------------------------------------------

    let press = null;
    let tookSelection = false;

    function annotating(e) {
        return !exploring && e.isTrusted && bridge !== null && !inControl(e);
    }

    function onLayer(e) {
        return host !== null && e.target === host;
    }

    // The pin under a click on the layer.
    function pinAt(e) {
        for (const el of shadow.elementsFromPoint(e.clientX, e.clientY))
            if (el.classList && el.classList.contains("pin") && !el.classList.contains("draft"))
                return el.dataset.id;
        return null;
    }

    function swallow(e) {
        e.stopImmediatePropagation();
    }

    const opts = {
        capture: true
    };

    // The page's handlers see none of these in Annotate mode; clicks on a
    // pin never reach the page in either mode.
    for (const type of ["pointerdown", "pointerup", "auxclick", "dblclick", "contextmenu", "selectstart", "touchstart", "touchend"])
        window.addEventListener(type, e => {
            if (annotating(e) || (e.isTrusted && onLayer(e)))
                swallow(e);
        }, opts);

    window.addEventListener("dragstart", e => {
        if (annotating(e)) {
            swallow(e);
            e.preventDefault();
        }
    }, opts);

    window.addEventListener("mousedown", e => {
        if (!e.isTrusted)
            return;
        if (onLayer(e)) {
            swallow(e);
            e.preventDefault();
            return;
        }
        if (!annotating(e))
            return;
        swallow(e);
        // A press inside an earlier selection would drag it, not select.
        if (e.button === 0 && e.detail < 2)
            window.getSelection()?.removeAllRanges();
        if (e.button === 0)
            press = {
                x: e.clientX,
                y: e.clientY
            };
    }, opts);

    window.addEventListener("mouseup", e => {
        if (!e.isTrusted)
            return;
        if (onLayer(e)) {
            swallow(e);
            return;
        }
        if (!annotating(e))
            return;
        swallow(e);
        tookSelection = false;
        if (e.button !== 0 || !press)
            return;
        // A drag (or a double click, which selects a word) that leaves a
        // selection is a text anchor; the click that ends it is not an
        // element click. A selection made before, by anyone, is not.
        const dragged = Math.hypot(e.clientX - press.x, e.clientY - press.y) >= DRAG || e.detail >= 2;
        press = null;
        const selection = window.getSelection();
        if (!dragged || !selection || selection.isCollapsed || selection.rangeCount === 0)
            return;
        const anchor = textAnchor(selection.getRangeAt(0));
        if (anchor) {
            tookSelection = true;
            // The note's highlight shows it from here on.
            selection.removeAllRanges();
            bridge.pick(JSON.stringify(anchor));
        }
    }, opts);

    window.addEventListener("click", e => {
        if (!e.isTrusted)
            return;
        if (onLayer(e)) {
            swallow(e);
            e.preventDefault();
            const id = pinAt(e);
            if (id !== null && bridge)
                bridge.pin(id);
            return;
        }
        if (!annotating(e))
            return;
        swallow(e);
        e.preventDefault();
        if (tookSelection) {
            tookSelection = false;
            return;
        }
        const target = e.target instanceof Element ? e.target : null;
        if (!target)
            return;
        window.getSelection()?.removeAllRanges();
        if (isBackground(target))
            bridge.dismiss();
        else
            bridge.pick(JSON.stringify(elementAnchor(target)));
    }, opts);

    window.addEventListener("mousemove", e => {
        if (!e.isTrusted || exploring)
            return;
        // Not the background: a click there picks nothing to outline; nor
        // a question's control, which the page has.
        const target = !onLayer(e) && e.target instanceof Element && !isBackground(e.target) && !inControl(e) ? e.target : null;
        if (target !== hovered) {
            hovered = target;
            scheduleRender();
        }
    }, {
        capture: true,
        passive: true
    });

    document.addEventListener("mouseleave", () => {
        hovered = null;
        scheduleRender();
    });

    window.addEventListener("scroll", scheduleRender, {
        capture: true,
        passive: true
    });
    window.addEventListener("resize", scheduleRender, {
        passive: true
    });

    // The page changing itself moves anchors (or takes the layer away).
    // Our own: the layer put back (or its attributes).
    const ours = r => r.target === host || (r.type === "childList" && [...r.addedNodes, ...r.removedNodes].every(n => n === host));
    const observer = new MutationObserver(records => {
        // Taken out by the page: put back at once, before any input.
        if (host && !host.isConnected)
            attachLayer();
        if (!records.every(ours))
            scheduleLocate();
    });

    // A form control's value is a property, not an attribute: choosing
    // another option of a <select> (which the text index reads) changes
    // no node, so the observer above never hears of it. The controls tell
    // us. (A checkbox's checked and an <input>'s or <textarea>'s value are
    // not in the index, which holds only a <select>'s shown option and
    // the text nodes, so they move nothing; the event is cheap.)
    for (const type of ["change", "input"])
        window.addEventListener(type, scheduleLocate, {
            capture: true,
            passive: true
        });

    // The user's own change to a question's control is its answer.
    function sendAnswer(q) {
        if (bridge && q.isConnected)
            bridge.answer(JSON.stringify(answerOf(q)));
    }

    // Questions typed in, waiting for a pause: question → timer.
    const typing = new Map();
    const TYPING_PAUSE = 500;

    function flushTyping() {
        for (const [q, timer] of typing) {
            clearTimeout(timer);
            sendAnswer(q);
        }
        typing.clear();
    }

    window.addEventListener("change", e => {
        if (!e.isTrusted || !bridge)
            return;
        const q = questionOf(e.target);
        if (!q)
            return;
        clearTimeout(typing.get(q));
        typing.delete(q);
        sendAnswer(q);
    }, {
        capture: true,
        passive: true
    });

    window.addEventListener("input", e => {
        if (!e.isTrusted || !bridge)
            return;
        const q = questionOf(e.target);
        if (!q || isChoice(e.target) || e.target instanceof HTMLSelectElement)
            return;
        clearTimeout(typing.get(q));
        typing.set(q, setTimeout(() => {
            typing.delete(q);
            sendAnswer(q);
        }, TYPING_PAUSE));
    }, {
        capture: true,
        passive: true
    });

    // The window losing focus (the user went to the agent window to send).
    window.addEventListener("blur", flushTyping);
    document.addEventListener("visibilitychange", flushTyping);

    function start() {
        observer.observe(document.documentElement, {
            childList: true,
            subtree: true,
            characterData: true,
            attributes: true
        });
        attachLayer();
        restoreAnswers();
        locate();
        render();
    }

    // --- The channel -----------------------------------------------------

    function connect() {
        new QWebChannel(qt.webChannelTransport, channel => {
            bridge = channel.objects.strata;
            exploring = bridge.exploring;
            color = bridge.color;
            ink = bridge.ink;
            bridge.exploringChanged.connect(() => {
                exploring = bridge.exploring;
                hovered = null;
                window.getSelection()?.removeAllRanges();
                scheduleRender();
            });
            const recolour = () => {
                color = bridge.color;
                ink = bridge.ink;
                scheduleRender();
            };
            bridge.colorChanged.connect(recolour);
            bridge.inkChanged.connect(recolour);
            rev = Number(bridge.rev) || 0;
            showChanges = bridge.changes === true;
            const rechange = () => {
                rev = Number(bridge.rev) || 0;
                showChanges = bridge.changes === true;
                scheduleRender();
            };
            bridge.revChanged.connect(rechange);
            bridge.changesChanged.connect(rechange);
            bridge.notesChanged.connect(() => setNotes(bridge.notes));
            setNotes(bridge.notes);
            lastPlaced = "";
            if (document.readyState !== "loading")
                start();
            else
                document.addEventListener("DOMContentLoaded", start, {
                    once: true
                });
        });
    }

    if (typeof qt !== "undefined" && qt.webChannelTransport)
        connect();
    else
        document.addEventListener("DOMContentLoaded", connect, {
            once: true
        });
})();
