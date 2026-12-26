//! logind's block inhibitors held by others, as holders of the awake part.
//!
//! logind's `ListInhibitors` names every inhibitor on the machine. Those
//! that hold the idle chain, suspend or shutting down off in `block` mode
//! are holders here: `org.freedesktop.ScreenSaver` callers, which
//! strata-idled holds for them (who is the caller's app id, named by its
//! desktop entry), and anything else, such as a script under
//! `systemd-inhibit` (who as it gave it). strata-core's own (keep awake's
//! and the portal's apps') are left out: the part lists those already, with
//! more to say. `delay` inhibitors hold nothing off for long and are left
//! out too.
//!
//! Each (pid, who, why) is one holder, with the kinds it holds merged. This
//! module never touches a bus ([`super::bus`] reads logind).

use serde_json::{json, Value};

use crate::portal::inhibit::names::UNKNOWN;

/// The kinds a holder is listed for, in the order its `what` lists them.
const KINDS: [&str; 3] = ["idle", "sleep", "shutdown"];

/// One of logind's `ListInhibitors` rows: what (colon-separated), who,
/// why, mode, uid, pid.
pub type Row = (String, String, String, String, u32, u32);

/// One holder's inhibitors, before naming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub pid: u32,
    pub who: String,
    pub why: String,
    /// Of [`KINDS`], in that order.
    pub what: Vec<String>,
    /// Held by strata-idled for a ScreenSaver caller.
    pub screensaver: bool,
}

/// The block inhibitors not held by `own` (strata-core's pids since login:
/// one kept across a restart carries the pid before), one group per
/// (pid, who, why) in the order logind listed them. Those of `idled`
/// (strata-idled's pids, likewise) are ScreenSaver callers.
pub fn group(rows: &[Row], own: &[u32], idled: &[u32]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (what, who, why, mode, _uid, pid) in rows {
        if mode != "block" || own.contains(pid) {
            continue;
        }
        let kinds: Vec<&str> = what.split(':').filter(|k| KINDS.contains(k)).collect();
        if kinds.is_empty() {
            continue;
        }
        let index = match groups
            .iter()
            .position(|g| g.pid == *pid && g.who == *who && g.why == *why)
        {
            Some(index) => index,
            None => {
                groups.push(Group {
                    pid: *pid,
                    who: who.clone(),
                    why: why.clone(),
                    what: Vec::new(),
                    screensaver: idled.contains(pid),
                });
                groups.len() - 1
            }
        };
        let group = &mut groups[index];
        for kind in kinds {
            if !group.what.iter().any(|k| k == kind) {
                group.what.push(kind.to_owned());
            }
        }
        group
            .what
            .sort_by_key(|k| KINDS.iter().position(|x| x == k));
    }
    groups
}

/// A holder as the part lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub group: Group,
    /// The name shown.
    pub app: String,
    /// When it was first seen (unix ms).
    pub since: i64,
}

impl Holder {
    fn same(&self, group: &Group) -> bool {
        self.group.pid == group.pid
            && self.group.who == group.who
            && self.group.why == group.why
            && self.group.screensaver == group.screensaver
    }

    pub fn to_json(&self) -> Value {
        let g = &self.group;
        json!({
            "id": format!("l:{}:{}:{:016x}", g.pid, g.who, fnv(&g.why)),
            "source": if g.screensaver { "screensaver" } else { "logind" },
            "app": self.app,
            "appId": if g.screensaver && !g.who.is_empty() { Value::from(g.who.clone()) } else { Value::Null },
            "reason": if g.why.is_empty() { Value::Null } else { Value::from(g.why.clone()) },
            "what": g.what,
            "since": self.since,
            "held": true,
        })
    }
}

/// The holders for `groups`, oldest first: one already `known` keeps its
/// name and when it was first seen; a new one is named now (a ScreenSaver
/// caller by `names`, the app id's desktop entry) and seen at `now`.
pub fn holders(
    groups: Vec<Group>,
    known: &[Holder],
    now: i64,
    names: &dyn Fn(&str) -> String,
) -> Vec<Holder> {
    let mut kept: Vec<Holder> = known
        .iter()
        .filter_map(|h| {
            groups.iter().find(|g| h.same(g)).map(|g| Holder {
                group: g.clone(),
                app: h.app.clone(),
                since: h.since,
            })
        })
        .collect();
    for g in groups {
        if known.iter().any(|h| h.same(&g)) {
            continue;
        }
        let app = if g.screensaver {
            names(&g.who)
        } else if g.who.trim().is_empty() {
            UNKNOWN.to_owned()
        } else {
            g.who.clone()
        };
        kept.push(Holder {
            group: g,
            app,
            since: now,
        });
    }
    kept
}

/// A stable short hash of a reason, for the holder's id (FNV-1a).
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(what: &str, who: &str, why: &str, mode: &str, pid: u32) -> Row {
        (what.into(), who.into(), why.into(), mode.into(), 1000, pid)
    }

    #[test]
    fn keeps_others_block_inhibitors_merged_per_holder() {
        let rows = vec![
            // strata-core's own.
            row("idle", "strata", "Keep awake", "block", 10),
            // A delay inhibitor: holds nothing off for long.
            row("sleep", "strata-lockd", "Lock before sleep", "delay", 11),
            // Nothing the part names.
            row("handle-lid-switch", "gnome", "lid", "block", 12),
            row("sleep:shutdown", "restic", "backing up home", "block", 13),
            row("idle", "restic", "backing up home", "block", 13),
            row(
                "idle",
                "org.chromium.Chromium",
                "Playing video",
                "block",
                20,
            ),
        ];
        let groups = group(&rows, &[10], &[20]);
        assert_eq!(
            groups,
            vec![
                Group {
                    pid: 13,
                    who: "restic".into(),
                    why: "backing up home".into(),
                    what: vec!["idle".into(), "sleep".into(), "shutdown".into()],
                    screensaver: false,
                },
                Group {
                    pid: 20,
                    who: "org.chromium.Chromium".into(),
                    why: "Playing video".into(),
                    what: vec!["idle".into()],
                    screensaver: true,
                },
            ]
        );
    }

    /// After restarts, inhibitors kept in the store name the pids before:
    /// still strata-core's own (left out) and strata-idled's (ScreenSaver).
    #[test]
    fn pids_before_a_restart_are_still_known() {
        let rows = vec![
            row("idle", "strata", "Keep awake", "block", 5),
            row("shutdown", "Files", "copying", "block", 6),
            row("idle", "chromium", "Playing video", "block", 30),
        ];
        let groups = group(&rows, &[5, 6, 7], &[30, 31]);
        assert_eq!(groups.len(), 1);
        assert!(groups[0].screensaver);
    }

    #[test]
    fn the_same_who_for_another_reason_is_another_holder() {
        let rows = vec![
            row("idle", "chromium", "Playing video", "block", 20),
            row("idle", "chromium", "Sharing the screen", "block", 20),
        ];
        assert_eq!(group(&rows, &[1], &[20]).len(), 2);
    }

    fn named(who: &str) -> String {
        format!("Named {who}")
    }

    #[test]
    fn holders_are_named_and_keep_when_first_seen() {
        let groups = group(
            &[
                row("sleep", "restic", "backing up home", "block", 13),
                row("idle", "chromium", "Playing video", "block", 20),
                row("sleep", "", "", "block", 30),
            ],
            &[1],
            &[20],
        );
        let first = holders(groups.clone(), &[], 100, &named);
        let shown: Vec<Value> = first.iter().map(Holder::to_json).collect();
        assert_eq!(shown[0]["source"], "logind");
        assert_eq!(shown[0]["app"], "restic");
        assert_eq!(shown[0]["appId"], Value::Null);
        assert_eq!(shown[0]["reason"], "backing up home");
        assert_eq!(shown[0]["what"], json!(["sleep"]));
        assert_eq!(shown[0]["since"], 100);
        assert_eq!(shown[0]["held"], true);
        assert_eq!(shown[1]["source"], "screensaver");
        assert_eq!(shown[1]["app"], "Named chromium");
        assert_eq!(shown[1]["appId"], "chromium");
        // No who: "An app", no reason.
        assert_eq!(shown[2]["app"], UNKNOWN);
        assert_eq!(shown[2]["reason"], Value::Null);

        // Read again later, with chromium first and restic gone: chromium
        // keeps its time and its place after nothing older.
        let again = holders(
            vec![groups[1].clone(), groups[2].clone()],
            &first,
            500,
            &|_| panic!("named again"),
        );
        assert_eq!(again.len(), 2);
        assert_eq!(again[0].app, "Named chromium");
        assert_eq!(again[0].since, 100);
        assert_eq!(again[1].since, 100);
        // The id stays while it is held.
        assert_eq!(again[0].to_json()["id"], shown[1]["id"]);
    }
}
