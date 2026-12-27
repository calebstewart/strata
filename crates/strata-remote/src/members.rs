//! Who else is in the bot's server, and whether setup may go on with them
//! there; and which categories are this bot's.
//!
//! A server may hold the owner, this bot, and others the owner confirmed in
//! the setup dialog (`agent.remote.confirm`): another host's strata bot,
//! say. Anyone not confirmed for this server, or anyone strata cannot name,
//! makes setup refuse. Decided here from what Discord said, so it is tested
//! without Discord.

use std::collections::HashSet;

/// The most others setup lists for the owner to confirm (strata-core
/// keeps as many). A server with more is refused outright.
pub const MAX_LISTED: usize = 50;

/// Someone in the server other than the owner and this bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Other {
    pub id: u64,
    pub name: String,
    pub bot: bool,
    /// Their roles grant Administrator, or they own the server: they can
    /// read every channel, private or not.
    pub admin: bool,
    /// The owner confirmed them for this server.
    pub confirmed: bool,
}

/// Who the owner confirmed, in which server (the `agentRemote` part's
/// `confirmed`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Confirmed {
    pub server: u64,
    pub members: HashSet<u64>,
}

/// Whether setup may go on.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nobody else, or only those confirmed: go on, with them.
    Go(Vec<Other>),
    /// Others nobody confirmed: show them all (`confirmed` set on those
    /// who were) and ask.
    Ask(Vec<Other>),
    /// How many members strata cannot name (no Server Members Intent, and
    /// not a bot it knows by its role): they can't be confirmed.
    Unnamed(u64),
}

/// Decides from who is there: `others` everyone named but the owner and
/// this bot, `unnamed` how many more there are that can't be named.
pub fn check(
    server: u64,
    mut others: Vec<Other>,
    unnamed: u64,
    confirmed: Option<&Confirmed>,
) -> Verdict {
    let confirmed = confirmed.filter(|c| c.server == server);
    for o in &mut others {
        o.confirmed = confirmed.is_some_and(|c| c.members.contains(&o.id));
    }
    others.sort_by(|a, b| {
        (!a.bot, a.name.to_lowercase(), a.id).cmp(&(!b.bot, b.name.to_lowercase(), b.id))
    });
    if unnamed > 0 {
        Verdict::Unnamed(unnamed)
    } else if others.iter().all(|o| o.confirmed) {
        Verdict::Go(others)
    } else {
        Verdict::Ask(others)
    }
}

/// How many members are left once the named ones are counted: the
/// server's member count, less this bot, the owner (when in it) and the
/// named others.
pub fn unnamed(count: u64, owner_in: bool, named: usize) -> u64 {
    count.saturating_sub(1 + u64::from(owner_in) + named as u64)
}

/// The summary's tail for those confirmed: ", with strata-desk, alex;
/// MEE6 can read every channel".
pub fn with(others: &[Other]) -> String {
    if others.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = others.iter().map(|o| o.name.as_str()).collect();
    let mut s = format!(", with {}", names.join(", "));
    let admins: Vec<&str> = others
        .iter()
        .filter(|o| o.admin)
        .map(|o| o.name.as_str())
        .collect();
    match admins.as_slice() {
        [] => {}
        [one] => s.push_str(&format!("; {one} can read every channel")),
        many => s.push_str(&format!("; {} can read every channel", many.join(", "))),
    }
    s
}

/// A category in the server, as far as choosing one goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: u64,
    pub name: String,
    pub position: i32,
    /// It has a member overwrite for this bot: this bot made it.
    pub ours: bool,
}

/// Which kind of category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Sessions,
    Intake,
}

impl Kind {
    pub fn base(self) -> &'static str {
        match self {
            Kind::Sessions => crate::discord::CATEGORY,
            Kind::Intake => crate::discord::INTAKE_CATEGORY,
        }
    }

    /// A category so named is of this kind: strata's own names by their
    /// start (so a host called "intake-box" changes nothing), a name the
    /// user gave by whether it says "intake".
    fn is(self, name: &str) -> bool {
        let name = name.to_lowercase();
        let intake = if name.starts_with(crate::discord::CATEGORY) {
            name.starts_with(crate::discord::INTAKE_CATEGORY)
        } else {
            name.contains("intake")
        };
        intake == (self == Kind::Intake)
    }
}

/// This bot's category of `kind`: one it made (its own overwrite is on it),
/// whatever it is called now, as long as the intake's still says "intake".
/// Another bot's, of the same name, is not. Of several, one with strata's
/// own name first, then the highest.
pub fn ours(categories: &[Category], kind: Kind) -> Option<&Category> {
    categories
        .iter()
        .filter(|c| c.ours && kind.is(&c.name))
        .min_by_key(|c| {
            (
                !c.name.to_lowercase().starts_with(kind.base()),
                c.position,
                c.id,
            )
        })
}

/// The name for a new category of `kind`: plain while no other category
/// has it, else after the host ("strata · desk"), so a second host's
/// stands apart from the first's.
pub fn new_name(categories: &[Category], kind: Kind, host: &str) -> String {
    let base = kind.base();
    if categories.iter().any(|c| c.name == base) {
        format!("{base} · {host}")
    } else {
        base.to_owned()
    }
}

/// The host's short name, for a category's: up to the first dot, at most
/// 32 characters; "host" without one.
pub fn host_name(raw: &str) -> String {
    let short: String = raw
        .trim()
        .split('.')
        .next()
        .unwrap_or("")
        .chars()
        .take(32)
        .collect();
    if short.is_empty() {
        "host".into()
    } else {
        short
    }
}

/// The machine's host name, from the kernel.
pub fn this_host() -> String {
    host_name(&std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn other(id: u64, name: &str, bot: bool) -> Other {
        Other {
            id,
            name: name.into(),
            bot,
            admin: false,
            confirmed: false,
        }
    }

    fn confirmed(server: u64, ids: &[u64]) -> Confirmed {
        Confirmed {
            server,
            members: ids.iter().copied().collect(),
        }
    }

    #[test]
    fn alone_goes_on() {
        assert_eq!(check(1, vec![], 0, None), Verdict::Go(vec![]));
    }

    #[test]
    fn others_are_asked_about_until_confirmed_in_that_server() {
        let found = vec![other(9, "alex", false), other(7, "strata-desk", true)];
        let Verdict::Ask(asked) = check(1, found.clone(), 0, None) else {
            panic!("not asked");
        };
        // Bots first.
        assert_eq!(asked[0].id, 7);
        assert!(asked.iter().all(|o| !o.confirmed));

        let Verdict::Go(with) = check(1, found.clone(), 0, Some(&confirmed(1, &[7, 9]))) else {
            panic!("did not go on");
        };
        assert!(with.iter().all(|o| o.confirmed));

        // Another server's confirmation counts for nothing.
        assert!(matches!(
            check(2, found.clone(), 0, Some(&confirmed(1, &[7, 9]))),
            Verdict::Ask(_)
        ));
        // Someone new: asked again, with the earlier ones marked.
        let Verdict::Ask(asked) = check(1, found, 0, Some(&confirmed(1, &[7]))) else {
            panic!("not asked");
        };
        assert!(asked[0].confirmed && !asked[1].confirmed);
    }

    #[test]
    fn members_nobody_can_name_refuse_even_when_the_rest_are_confirmed() {
        let found = vec![other(7, "strata-desk", true)];
        assert_eq!(
            check(1, found, 1, Some(&confirmed(1, &[7]))),
            Verdict::Unnamed(1)
        );
    }

    #[test]
    fn the_unnamed_are_what_the_count_leaves() {
        // The owner, this bot, one named bot.
        assert_eq!(unnamed(3, true, 1), 0);
        assert_eq!(unnamed(4, true, 1), 1);
        // The owner is not in it: the third member is somebody else.
        assert_eq!(unnamed(3, false, 1), 1);
        assert_eq!(unnamed(1, true, 0), 0);
    }

    #[test]
    fn the_summary_names_who_is_there_and_who_reads_everything() {
        assert_eq!(with(&[]), "");
        let mut admin = other(8, "MEE6", true);
        admin.admin = true;
        assert_eq!(
            with(&[other(7, "strata-desk", true), admin]),
            ", with strata-desk, MEE6; MEE6 can read every channel"
        );
    }

    fn cat(id: u64, name: &str, ours: bool) -> Category {
        Category {
            id,
            name: name.into(),
            position: id as i32,
            ours,
        }
    }

    #[test]
    fn a_bot_finds_its_own_categories_by_its_overwrite_not_their_names() {
        let all = [
            cat(1, "strata intake", false),
            cat(2, "strata", false),
            cat(3, "strata intake · desk", true),
            cat(4, "Phone", true),
        ];
        assert_eq!(ours(&all, Kind::Intake).map(|c| c.id), Some(3));
        // Renamed by the user: still its own.
        assert_eq!(ours(&all, Kind::Sessions).map(|c| c.id), Some(4));
        // A single-bot install's: plain names, its overwrite.
        let one = [cat(1, "strata intake", true), cat(2, "strata", true)];
        assert_eq!(ours(&one, Kind::Intake).map(|c| c.id), Some(1));
        assert_eq!(ours(&one, Kind::Sessions).map(|c| c.id), Some(2));
        // Of two, strata's own name, then the highest.
        let two = [
            cat(9, "Old phone", true),
            cat(8, "strata", true),
            cat(7, "Phone", true),
        ];
        assert_eq!(ours(&two, Kind::Sessions).map(|c| c.id), Some(8));
        assert_eq!(ours(&two[..1], Kind::Sessions).map(|c| c.id), Some(9));
        assert_eq!(
            ours(&[two[0].clone(), two[2].clone()], Kind::Sessions).map(|c| c.id),
            Some(7)
        );
        // A host's name says nothing about the kind.
        let host = [
            cat(5, "strata intake · intake-box", true),
            cat(6, "strata · intake-box", true),
        ];
        assert_eq!(ours(&host, Kind::Intake).map(|c| c.id), Some(5));
        assert_eq!(ours(&host, Kind::Sessions).map(|c| c.id), Some(6));
        // Another bot's only: none of its own.
        assert_eq!(ours(&all[..2], Kind::Sessions), None);
    }

    #[test]
    fn a_new_category_is_named_after_the_host_only_beside_another() {
        assert_eq!(new_name(&[], Kind::Sessions, "desk"), "strata");
        let first = [cat(1, "strata intake", false), cat(2, "strata", false)];
        assert_eq!(new_name(&first, Kind::Sessions, "desk"), "strata · desk");
        assert_eq!(
            new_name(&first, Kind::Intake, "desk"),
            "strata intake · desk"
        );
    }

    #[test]
    fn host_names_are_short() {
        assert_eq!(host_name("desk.lan\n"), "desk");
        assert_eq!(host_name(""), "host");
        assert_eq!(host_name(&"x".repeat(40)).len(), 32);
    }
}
