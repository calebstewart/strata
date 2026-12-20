# Logo

The strata mark is a dark rounded tile with the status line across the top (in project colours) and fainter layers below it. Colours are Catppuccin Mocha, from `nix/theme.nix`. The mark avoids cyan and mauve, which are signal colours in strata (unread, agent needs you). The files are hand-written SVG on a 64×64 `viewBox`, with no text, fonts or external references.

| File | Use |
| --- | --- |
| `strata.svg` | Main mark, full colour. Use it in the README header, as the GitHub avatar or social image (export to PNG at the size needed), and anywhere 32px or larger. |
| `strata-mono.svg` | One-colour version using `currentColor`. Use it inline in a page that sets `color`, or in the shell UI. |
| `strata-favicon.svg` | Simplified mark for 16–32px. Use it as the docs-site favicon (`<link rel="icon" type="image/svg+xml" href="strata-favicon.svg">`). |

The tile is part of the mark, so keep it in every use.
