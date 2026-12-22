.pragma library
// Web addresses written out in text, for Ctrl+click (SelectableText.qml).
//
// strata-core only makes links of `[t](url)` and `<url>` (markdown.rs); an
// address the agent or a tool spells out as plain text stays text. These
// find such addresses in what is shown, so every view gets them: replies,
// prompts, code blocks, tables and tool output.
//
// Only http and https. An address is `http://` or `https://` (any case),
// not run on from a letter or digit before it, up to a space, a quote,
// `<`, `>` or a backtick. Then trailing `. , ; : ! ? ' *` are dropped, and a
// `)`, `]` or `}` that has no partner opening in the address, so
// `(see https://e.org/a_(b)).` keeps `a_(b)`.
//
// `mark` adds markup around the addresses in markup that is already safe
// (strata-core's subset, syntax.js's, or escaped plain text): it inserts
// fixed tags between the characters of its text and never changes or reads
// as markup anything else, so the characters drawn, selected and copied
// stay the same. Addresses inside a link (`<a>`) are left as they are.
//
// Pure functions of their arguments, checked by nix/tests/links.nix.

const closers = {
    ")": "(",
    "]": "[",
    "}": "{"
};

// Cheap: whether `text` could have an address at all.
function has(text) {
    return /https?:\/\//i.test(String(text ?? ""));
}

function count(s, c) {
    let n = 0;
    for (const x of s)
        if (x === c)
            n++;
    return n;
}

// The addresses in plain `text`: [{start, end, url}], `end` exclusive, in
// UTF-16 code units.
function find(text) {
    const t = String(text ?? "");
    const out = [];
    const re = /https?:\/\/[^\s<>"`]+/gi;
    let m;
    while ((m = re.exec(t)) !== null) {
        const start = m.index;
        if (start > 0 && /[A-Za-z0-9]/.test(t[start - 1]))
            continue;
        let url = m[0];
        for (;;) {
            const c = url[url.length - 1];
            if (".,;:!?'*".indexOf(c) >= 0)
                url = url.slice(0, -1);
            else if (closers[c] !== undefined && count(url, closers[c]) < count(url, c))
                url = url.slice(0, -1);
            else
                break;
        }
        // Something after the scheme, and not only slashes.
        if (!/^https?:\/\/[^/]/i.test(url))
            continue;
        out.push({
            start: start,
            end: start + url.length,
            url: url
        });
    }
    return out;
}

// The address at `offset` in `ranges` (from find), or "".
function at(ranges, offset) {
    for (const r of ranges ?? [])
        if (offset >= r.start && offset < r.end)
            return r.url;
    return "";
}

const named = {
    amp: "&",
    lt: "<",
    gt: ">",
    quot: "\"",
    apos: "'",
    nbsp: "\u00a0"
};

// The text an entity at `i` in `m` stands for, and where it ends; null when
// `&` there starts no entity (it is then one character of text).
function entity(m, i) {
    const r = /^&(#[xX][0-9a-fA-F]{1,6}|#[0-9]{1,7}|[A-Za-z]{2,8});/.exec(m.slice(i, i + 12));
    if (!r)
        return null;
    const name = r[1];
    let text = named[name];
    if (name[0] === "#") {
        const code = name[1] === "x" || name[1] === "X" ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
        text = code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : "\ufffd";
    }
    return {
        text: text ?? "\ufffd",
        end: i + r[0].length
    };
}

// Walks markup: `tag(tag)` for each tag, `text(chars, from, to)` for each
// character or entity of text, with the markup it came from.
function walk(m, tag, text) {
    let i = 0;
    while (i < m.length) {
        if (m[i] === "<") {
            const j = m.indexOf(">", i);
            if (j > i) {
                tag(m.slice(i, j + 1));
                i = j + 1;
                continue;
            }
        }
        if (m[i] === "&") {
            const e = entity(m, i);
            if (e) {
                text(e.text, i, e.end);
                i = e.end;
                continue;
            }
        }
        text(m[i], i, i + 1);
        i++;
    }
}

// `markup` with each address outside a link wrapped in an underline in
// `colour`; "" when it has none, so a view can skip it.
function mark(markup, colour) {
    const m = String(markup ?? "");
    if (!has(m))
        return "";
    // The text as drawn, and which of its characters are inside a link. A
    // line break is a character that is never part of an address.
    let text = "";
    const linked = [];
    let depth = 0;
    walk(m, tag => {
        if (/^<a[\s>]/i.test(tag))
            depth++;
        else if (/^<\/a\s*>$/i.test(tag))
            depth = Math.max(0, depth - 1);
        else if (/^<br\s*\/?>$/i.test(tag)) {
            text += "\n";
            linked.push(false);
        }
    }, chars => {
        text += chars;
        for (let k = 0; k < chars.length; k++)
            linked.push(depth > 0);
    });
    const on = new Array(text.length).fill(false);
    let any = false;
    for (const r of find(text)) {
        let inLink = false;
        for (let k = r.start; k < r.end; k++)
            inLink = inLink || linked[k];
        if (inLink)
            continue;
        for (let k = r.start; k < r.end; k++)
            on[k] = true;
        any = true;
    }
    if (!any)
        return "";
    // Again, with the underline opened before an address's first character
    // and closed after its last, and around every tag inside one, so the
    // tags stay nested.
    const open = "<u><font color=\"" + colour + "\">";
    const close = "</font></u>";
    let out = "";
    let k = 0;
    let opened = false;
    walk(m, tag => {
        if (opened) {
            out += close;
            opened = false;
        }
        out += tag;
        if (/^<br\s*\/?>$/i.test(tag))
            k++;
    }, (chars, from, to) => {
        if (on[k] !== opened) {
            out += on[k] ? open : close;
            opened = on[k];
        }
        out += m.slice(from, to);
        k += chars.length;
    });
    if (opened)
        out += close;
    return out;
}
