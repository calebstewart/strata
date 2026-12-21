# Logo

The strata mark is a dark rounded tile with the status line across the top (in project colours) and fainter layers below it. Colours are Catppuccin Mocha, from `nix/theme.nix`. The mark avoids cyan and mauve, which are signal colours in strata (unread, agent needs you). The files are hand-written SVG on a 64×64 `viewBox`, with no text, fonts or external references.

| File | Use |
| --- | --- |
| `strata.svg` | Main mark, full colour. Used in the README header. The docs site renders it to `strata.png` (512px, the `og:image` link preview) and `apple-touch-icon.png` (180px) at build time (`nix/docs-site.nix`). Use it for the GitHub avatar or social preview too (upload a PNG export). |
| `strata-mono.svg` | One-colour version using `currentColor`, for a page that sets `color`. Copied to the docs site but not linked from it yet. |
| `strata-favicon.svg` | Simplified mark for 16–32px. Used as the docs site's favicon and in its top bar (`site/templates/base.html`). |

`site/stage.py` copies every `assets/strata*.svg` into the site's static files.

The shell draws the same small mark natively in `shell/StrataMark.qml`, in the theme's colours rather than from the SVG, so it follows a custom palette. It is the icon of strata's own notifications (source `system`, such as the unlock summary) in toasts, the notification centre and the overlay.

The tile is part of the mark, so keep it in every use.
