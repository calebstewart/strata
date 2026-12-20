// What a design's page is given of the theme (#162): the agent UI's colours,
// fonts and radii as --strata-* names to CSS values, from Theme alone.
// DesignView hands `vars` to DesignPage, which puts them on :root. The
// names are in docs/agents.md ("Design mode") and the agent's guidance
// (sidecar/strata_sidecar/design.py); nix/tests/design-theme.qml checks the
// two lists agree.
import QtQuick

QtObject {
    // A CSS font-family list: the family quoted, then a generic fallback.
    function family(name, generic) {
        return '"' + String(name).replace(/[\\"]/g, "") + '", ' + generic;
    }

    readonly property var vars: ({
            "--strata-background": String(Theme.background),
            "--strata-surface": String(Theme.surface),
            "--strata-surface-high": String(Theme.surfaceHigh),
            "--strata-text": String(Theme.foreground),
            "--strata-text-2": String(Theme.text2),
            "--strata-text-3": String(Theme.text3),
            "--strata-border": String(Theme.muted),
            "--strata-accent": String(Theme.accent),
            "--strata-ok": String(Theme.ok),
            "--strata-warning": String(Theme.warn),
            "--strata-error": String(Theme.error),
            "--strata-font-sans": family(Theme.sans, "system-ui, sans-serif"),
            "--strata-font-mono": family(Theme.mono, "ui-monospace, monospace"),
            "--strata-font-size": Theme.bodySize + "px",
            "--strata-radius-chip": Theme.radiusChip + "px",
            "--strata-radius-row": Theme.radiusRow + "px",
            "--strata-radius-card": Theme.radiusCard + "px",
            "--strata-radius-panel": Theme.radiusPanel + "px"
        })
}
