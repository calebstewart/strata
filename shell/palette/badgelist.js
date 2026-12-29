.pragma library
.import "../badges.js" as Badges
// The palette's badges mode (#563): every app badge, one row per app, which
// the overlay Apps box's "+N more" chip opens (BadgeList.show). Pure, so
// nix/tests/palette-badges.nix checks it without Quickshell; Palette.qml
// (`listingBadges`) ranks and draws the rows.
//
// The rows keep the part's order (those that pulse first, then by when each
// appeared), as the shade does. Each is kind "app" (the word its row shows)
// under a key of its own, "badge:<app id>", never recorded with
// palette.record, so frecency cannot reorder them. `badgeApp` marks a badge
// row: Enter focuses or launches that app (badges.js activate). The label is the badge's
// `name` (the verified app's desktop-file name, else its id): nothing the
// app sent is drawn or matched. The app id is `extra`: it matches, ranked
// lower and unhighlighted.

// `part` is strata-core's `badges` part; `icons` maps an app id to its icon
// (as iconFor gives it), "" or missing for none.
function entries(part, icons) {
    return Badges.list(part).filter(b => b && b.app).map(b => ({
                kind: "app",
                key: "badge:" + b.app,
                label: b.name || String(b.app),
                extra: String(b.app),
                icon: (icons && icons[b.app]) || "",
                hint: Badges.progressText(b.progress),
                badge: b,
                badgeApp: String(b.app)
            }));
}

// The footer: the keys. `rows` the rows shown, `from` how the mode was
// opened ("palette": Esc goes back to the search; else it closes).
function keys(state) {
    const esc = "Esc " + (state?.from === "palette" ? "back" : "close");
    return (state?.rows > 0 ? "↑↓ choose  -  Enter focus or launch  -  " : "") + esc;
}

// What an empty list says.
function emptyText(state) {
    return state?.query ? "No matches" : "No badges";
}
