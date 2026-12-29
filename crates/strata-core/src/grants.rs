//! The permissions strata's own surfaces ask for, in one place: what each
//! grant is called, where its answer is kept in the XDG permission store,
//! and the lines its card shows.
//!
//! Each surface's Access card ([`crate::project::bus::card_body`],
//! [`crate::badges::card_body`], [`crate::commands::CARD_TITLE`],
//! [`crate::sendto::card_body`]) builds its
//! text from its entry here, and so does the one card of
//! [`crate::permissions1`], which asks for several at once. The two cannot
//! drift apart: an item on that card is the same grant, with the same words,
//! as on the surface's own card.
//!
//! `name` is what the palette's Permissions mode calls the grant
//! (shell/palette/permissions.js `names`, and "Palette commands").
//!
//! [`CAMERA`] and [`SCREENSHOT`] are the portals' own (#578): the answer is
//! read by xdg-desktop-portal, so [`crate::permissions1`] asks for them only
//! where the portal looks the app up under the id it claims. Background is
//! not here: with nothing stored, the portal lets a Flatpak run in the
//! background without asking, so a row would spare no card and unticking it
//! would stop nothing.
//!
//! The entries of [`ALL`] are the grants that are one per app. An overlay
//! tile's is one per tile, and its card names the tile's label and kind, so
//! its row ([`TILES`], #577) is built for each request from what the app
//! says of the tile ([`crate::permissions1::TileAsk`]).

/// Where an app's answer is kept under the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreId {
    /// One id every app has an entry under.
    Fixed(&'static str),
    /// An id of its own per app: the app id.
    AppId,
}

/// One line of what a grant allows.
#[derive(Debug, Clone, Copy)]
pub struct Line {
    /// Stable, for a reply's `omitted`.
    pub key: &'static str,
    /// The line, for the app named `name`.
    pub text: fn(name: &str) -> String,
    /// Left out for a Flatpak, which may not do it.
    pub host_only: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Permission {
    /// The id an app asks for, and the kind's name in
    /// `programs.strata.permissions`.
    pub id: &'static str,
    /// What Permissions mode calls it: a row's heading.
    pub name: &'static str,
    pub table: &'static str,
    pub store_id: StoreId,
    /// The data's label is the app's name (the id is the app's own).
    pub labelled: bool,
    pub lines: &'static [Line],
    /// A Flatpak may not have it at all.
    pub host_only: bool,
    /// xdg-desktop-portal's: it reads the answer itself, under the id it
    /// knows the app by.
    pub portal: bool,
    /// Denied, a host app could still do it itself (docs/permissions.md,
    /// What a "no" is worth). The others are strata's own to withhold.
    /// shell/palette/permissions.js `advisory` says the same of a stored
    /// answer.
    pub advisory: bool,
}

impl Permission {
    /// The store id `app`'s answer is under.
    pub fn store_id(&self, app: &str) -> String {
        match self.store_id {
            StoreId::Fixed(id) => id.to_owned(),
            StoreId::AppId => app.to_owned(),
        }
    }

    /// The lines shown for the app `name`, and the keys of those left out.
    pub fn lines(&self, name: &str, sandboxed: bool) -> (Vec<String>, Vec<&'static str>) {
        let mut shown = Vec::new();
        let mut omitted = Vec::new();
        for line in self.lines {
            if sandboxed && line.host_only {
                omitted.push(line.key);
            } else {
                shown.push((line.text)(name));
            }
        }
        (shown, omitted)
    }
}

fn projects_names(_: &str) -> String {
    "Names and folders of your projects, and which one is in front".to_owned()
}

fn projects_front(name: &str) -> String {
    format!("Bring a project to the front when you click something of {name}\u{2019}s")
}

fn projects_windows(_: &str) -> String {
    "Put its own windows in a project, and add its folders to the file chooser".to_owned()
}

fn projects_terminal(_: &str) -> String {
    "Open a terminal in a project".to_owned()
}

fn attention_urgent(name: &str) -> String {
    format!(
        "When {name} marks something urgent, the status line pulses and the lock \
         counts it as needing you. Its count shows either way."
    )
}

/// The commands card's title and subtitle ([`crate::commands`]).
pub const COMMANDS_TITLE: &str = "Add commands to the palette?";
pub const COMMANDS_SUBTITLE: &str = "They show in the palette while the app runs.";

fn commands_line(_: &str) -> String {
    format!(
        "{}. {COMMANDS_SUBTITLE}",
        COMMANDS_TITLE.trim_end_matches('?')
    )
}

fn share_send_to(name: &str) -> String {
    format!(
        "{name} is listed in Send to\u{2026} on screenshots and recordings, and gets \
         only what you pick it for."
    )
}

/// Projects1 (#554, [`crate::project::bus`]).
pub const PROJECTS: Permission = Permission {
    id: "projects",
    name: "Projects",
    table: "strata-projects",
    store_id: StoreId::Fixed("projects"),
    labelled: false,
    lines: &[
        Line {
            key: "names",
            text: projects_names,
            host_only: false,
        },
        Line {
            key: "front",
            text: projects_front,
            host_only: false,
        },
        Line {
            key: "windows",
            text: projects_windows,
            host_only: false,
        },
        Line {
            key: "terminal",
            text: projects_terminal,
            host_only: true,
        },
    ],
    host_only: false,
    portal: false,
    advisory: true,
};

/// A badge's urgent pulse (#561, [`crate::badges`]).
pub const ATTENTION: Permission = Permission {
    id: "attention",
    name: "Asking for your attention",
    table: "strata-attention",
    store_id: StoreId::Fixed("urgent"),
    labelled: false,
    lines: &[Line {
        key: "urgent",
        text: attention_urgent,
        host_only: false,
    }],
    host_only: false,
    portal: false,
    advisory: false,
};

/// Palette commands (#523, [`crate::commands`]).
pub const COMMANDS: Permission = Permission {
    id: "commands",
    name: "Palette commands",
    table: "strata-commands",
    store_id: StoreId::AppId,
    labelled: true,
    lines: &[Line {
        key: "commands",
        text: commands_line,
        host_only: false,
    }],
    host_only: false,
    portal: false,
    advisory: false,
};

/// Share targets (#574, [`crate::sendto`]).
pub const SHARE: Permission = Permission {
    id: "share",
    name: "Share targets",
    table: "strata-share",
    store_id: StoreId::Fixed("share"),
    labelled: false,
    lines: &[Line {
        key: "send-to",
        text: share_send_to,
        host_only: false,
    }],
    host_only: false,
    portal: false,
    advisory: false,
};

fn camera_line(_: &str) -> String {
    "Use your camera without asking each time. The status line shows while a camera is in use."
        .to_owned()
}

fn screenshot_line(_: &str) -> String {
    "Take a screenshot of anything on your screen, at any time, without asking".to_owned()
}

/// The Camera portal's answer (#578; xdg-desktop-portal's `src/camera.c`).
pub const CAMERA: Permission = Permission {
    id: "camera",
    name: "Camera",
    table: "devices",
    store_id: StoreId::Fixed("camera"),
    labelled: false,
    lines: &[Line {
        key: "camera",
        text: camera_line,
        host_only: false,
    }],
    host_only: false,
    portal: true,
    advisory: true,
};

/// The Screenshot portal's answer (#578; `src/screenshot.c`), which it reads
/// only for a screenshot taken without the user choosing it.
pub const SCREENSHOT: Permission = Permission {
    id: "screenshot",
    name: "Screenshot",
    table: "screenshot",
    store_id: StoreId::Fixed("screenshot"),
    labelled: false,
    lines: &[Line {
        key: "screenshot",
        text: screenshot_line,
        host_only: false,
    }],
    host_only: false,
    portal: true,
    advisory: true,
};

/// The overlay tiles' kind ([`crate::tiles`]), asked for as `tiles:<tile-id>`.
/// Not a [`Permission`]: each tile is a grant of its own.
pub const TILES: &str = "tiles";

/// What Permissions mode calls the tile labelled `label`.
pub fn tile_name(label: &str) -> String {
    format!("Overlay tile \u{201c}{label}\u{201d}")
}

/// Every grant that is one per app, in the order a card lists them. A card's
/// tiles come after them.
pub const ALL: &[Permission] = &[PROJECTS, ATTENTION, COMMANDS, SHARE, CAMERA, SCREENSHOT];

pub fn get(id: &str) -> Option<&'static Permission> {
    ALL.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entries_are_the_surfaces_own() {
        assert_eq!(PROJECTS.table, crate::project::bus::TABLE);
        assert_eq!(
            PROJECTS.store_id,
            StoreId::Fixed(crate::project::bus::GRANT_ID)
        );
        assert_eq!(ATTENTION.table, crate::badges::TABLE);
        assert_eq!(ATTENTION.store_id, StoreId::Fixed(crate::badges::URGENT_ID));
        assert_eq!(COMMANDS.table, crate::commands::TABLE);
        assert_eq!(COMMANDS.store_id("a.b"), "a.b");
        assert_eq!(PROJECTS.store_id("a.b"), "projects");
        assert_eq!(SHARE.table, crate::sendto::TABLE);
        assert_eq!(SHARE.store_id, StoreId::Fixed(crate::sendto::GRANT_ID));
    }

    #[test]
    fn ids_are_unique_and_plain() {
        let mut seen = std::collections::HashSet::new();
        for p in ALL {
            assert!(crate::extapp::plain_id(p.id, 32), "{}", p.id);
            assert!(seen.insert(p.id), "{} twice", p.id);
            assert_eq!(get(p.id).map(|q| q.table), Some(p.table));
        }
        // One per tile, not one per app.
        assert!(get(TILES).is_none());
        // The portal allows it unasked (see the module docs).
        assert!(get("background").is_none());
    }

    #[test]
    fn the_portals_are_kept_where_the_portal_reads_them() {
        for p in ALL.iter().filter(|p| p.portal) {
            let id = p.store_id("a.b");
            assert!(crate::portal::permissions::NIX_TABLES.contains(&p.table));
            assert!(crate::portal::permissions::known(p.table).is_some_and(|t| t.ask));
            assert!(matches!(
                (p.table, id.as_str()),
                ("devices", "camera") | ("screenshot", "screenshot")
            ));
        }
        assert_eq!(ALL.iter().filter(|p| p.portal).count(), 2);
    }

    #[test]
    fn a_host_app_can_go_round_a_denial_of_what_is_not_stratas_to_give() {
        // As shell/palette/permissions.js `advisory`.
        let advisory: Vec<&str> = ALL.iter().filter(|p| p.advisory).map(|p| p.id).collect();
        assert_eq!(advisory, ["projects", "camera", "screenshot"]);
    }

    #[test]
    fn the_nix_kinds_are_the_ids() {
        // programs.strata.permissions.<id>, and Config's nix_* readers.
        let kinds = [
            "projects",
            "attention",
            "commands",
            "share",
            "camera",
            "screenshot",
        ];
        assert_eq!(ALL.iter().map(|p| p.id).collect::<Vec<_>>(), kinds);
    }

    #[test]
    fn a_flatpak_is_not_told_of_the_terminal() {
        let (host, none) = PROJECTS.lines("Ed", false);
        assert_eq!(host.len(), 4);
        assert!(none.is_empty());
        assert_eq!(
            host[1],
            "Bring a project to the front when you click something of Ed\u{2019}s"
        );
        let (sandboxed, omitted) = PROJECTS.lines("Ed", true);
        assert_eq!(sandboxed, host[..3]);
        assert_eq!(omitted, ["terminal"]);
    }

    #[test]
    fn the_commands_line_says_what_its_card_says() {
        assert_eq!(
            COMMANDS.lines("X", false).0,
            ["Add commands to the palette. They show in the palette while the app runs."]
        );
    }
}
