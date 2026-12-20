// DesignTheme (shell/design/DesignTheme.qml): the variables a design's page
// is given, from the generated Theme; run by nix/tests/design-page.nix,
// offscreen, with the real generated Theme (as a plain QtObject).
//
// - The names are exactly the ones the agent's guidance lists
//   (THEME_VARIABLES in sidecar/strata_sidecar/design.py, read by
//   design-page.nix), so renaming or dropping one on either side fails.
// - Each takes its value from the Theme role it is for.
import QtQuick
import QtTest
import "../design"

Item {
    // Replaced by design-page.nix.
    readonly property var listed: @THEME_VARIABLES@

    DesignTheme {
        id: theme
    }

    TestCase {
        name: "DesignTheme"

        function test_names_match_the_guidance() {
            verify(listed.length > 0, "the guidance's list was read");
            compare(Object.keys(theme.vars).sort(), listed.slice().sort());
        }

        function test_values_from_theme() {
            const v = theme.vars;
            compare(v["--strata-background"], String(Theme.background));
            compare(v["--strata-surface"], String(Theme.surface));
            compare(v["--strata-surface-high"], String(Theme.surfaceHigh));
            compare(v["--strata-text"], String(Theme.foreground));
            compare(v["--strata-text-2"], String(Theme.text2));
            compare(v["--strata-text-3"], String(Theme.text3));
            compare(v["--strata-border"], String(Theme.muted));
            compare(v["--strata-accent"], String(Theme.accent));
            compare(v["--strata-ok"], String(Theme.ok));
            compare(v["--strata-warning"], String(Theme.warn));
            compare(v["--strata-error"], String(Theme.error));
            compare(v["--strata-radius-chip"], Theme.radiusChip + "px");
            compare(v["--strata-radius-row"], Theme.radiusRow + "px");
            compare(v["--strata-radius-card"], Theme.radiusCard + "px");
            compare(v["--strata-radius-panel"], Theme.radiusPanel + "px");
        }

        function test_colours_are_css() {
            // Colours are written as #rrggbb, which a page reads as it is.
            for (const name of ["background", "surface", "surface-high", "text", "text-2", "text-3", "border", "accent", "ok", "warning", "error"])
                verify(/^#[0-9a-f]{6}([0-9a-f]{2})?$/.test(theme.vars["--strata-" + name]), name + ": " + theme.vars["--strata-" + name]);
        }

        function test_font_size_is_the_body_size() {
            // The generated Theme's `bodySize` (nix/theme.nix), the body
            // font's own pixel size, whole pixels.
            verify(Theme.bodySize > 0);
            compare(Theme.bodySize, Theme.body.pixelSize);
            compare(theme.vars["--strata-font-size"], Theme.body.pixelSize + "px");
        }

        function test_fonts_are_quoted_with_a_fallback() {
            compare(theme.vars["--strata-font-sans"], '"' + Theme.sans + '", system-ui, sans-serif');
            compare(theme.vars["--strata-font-mono"], '"' + Theme.mono + '", ui-monospace, monospace');
            // A quote or backslash in a family cannot break out of the string.
            compare(theme.family('A"B\\C', "serif"), '"ABC", serif');
        }
    }
}
