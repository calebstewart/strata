//! A click on a card, and whether to apply it (docs/proposals/
//! phone-approvals.md, "Interactions, stale buttons, races").
//!
//! Anyone in the server can click any button, and anyone holding the bot's
//! token can edit a card or post one that looks like it. So a click is
//! applied only when all of these hold:
//!
//! 1. It comes from the owner, in the configured server.
//! 2. It is on the message strata posted for that request.
//! 3. That message still shows what strata posted (its fingerprint).
//! 4. For Allow, the card offered Allow.
//! 5. The request still waits (`agent.request.answer` has the last word:
//!    the first answer wins, and a late one changes nothing).
//!
//! Anything else is refused with a reason only the clicker sees.

/// What a button asks for, from its `custom_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Allow(i64),
    Deny(i64),
    /// Deny, with a reason typed in a modal (free text).
    DenyWithReason(i64),
    /// A question's option, by index.
    Pick(i64, usize),
    /// A question answered in a modal (free text).
    Other(i64),
    /// Raise the request at the desk.
    Open(i64),
}

impl Action {
    pub fn parse(custom_id: &str) -> Option<Self> {
        let mut parts = custom_id.split(':');
        let kind = parts.next()?;
        let id: i64 = parts.next()?.parse().ok()?;
        let action = match kind {
            "a" => Action::Allow(id),
            "d" => Action::Deny(id),
            "r" => Action::DenyWithReason(id),
            "x" => Action::Other(id),
            "o" => Action::Open(id),
            "q" => Action::Pick(id, parts.next()?.parse().ok()?),
            _ => return None,
        };
        parts.next().is_none().then_some(action)
    }

    pub fn request(self) -> i64 {
        match self {
            Action::Allow(id)
            | Action::Deny(id)
            | Action::DenyWithReason(id)
            | Action::Pick(id, _)
            | Action::Other(id)
            | Action::Open(id) => id,
        }
    }

    /// It sends the agent text typed on the phone.
    pub fn is_free_text(self) -> bool {
        matches!(self, Action::DenyWithReason(_) | Action::Other(_))
    }
}

/// Who may answer: one user, in one server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub user: u64,
    pub guild: u64,
}

/// A card strata posted for a waiting request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posted {
    pub message: u64,
    pub fingerprint: String,
    /// The card offers Allow.
    pub allows: bool,
}

/// A click, as the interaction reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Click {
    pub guild: Option<u64>,
    pub user: u64,
    pub message: u64,
    /// The fingerprint of the message as the interaction carries it.
    pub fingerprint: String,
    pub custom_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Apply(Action),
    /// Refused, with what the clicker is told.
    Refuse(&'static str),
}

/// Whether to apply `click`. `posted` is what strata posted for the request
/// the click names, if it still waits; `free_text` whether typing to the
/// agent from the phone is on.
pub fn check(
    owner: Owner,
    click: &Click,
    posted: impl Fn(i64) -> Option<Posted>,
    free_text: bool,
) -> Verdict {
    if click.guild != Some(owner.guild) || click.user != owner.user {
        return Verdict::Refuse("Not yours to answer.");
    }
    let Some(action) = Action::parse(&click.custom_id) else {
        return Verdict::Refuse("That button isn't one of strata's.");
    };
    let Some(card) = posted(action.request()) else {
        return Verdict::Refuse("Already answered, or no longer waiting.");
    };
    if card.message != click.message {
        return Verdict::Refuse("That isn't the card strata posted for this request.");
    }
    if card.fingerprint != click.fingerprint {
        return Verdict::Refuse(
            "This card was changed after strata posted it. Answer at your desk.",
        );
    }
    if matches!(action, Action::Allow(_)) && !card.allows {
        return Verdict::Refuse("This request can't be allowed from the phone.");
    }
    if action.is_free_text() && !free_text {
        return Verdict::Refuse("Typing to agents from the phone is off.");
    }
    Verdict::Apply(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: Owner = Owner { user: 1, guild: 10 };

    fn card(allows: bool) -> Posted {
        Posted {
            message: 100,
            fingerprint: "fp".into(),
            allows,
        }
    }

    fn click(custom_id: &str) -> Click {
        Click {
            guild: Some(10),
            user: 1,
            message: 100,
            fingerprint: "fp".into(),
            custom_id: custom_id.into(),
        }
    }

    fn waiting(allows: bool) -> impl Fn(i64) -> Option<Posted> {
        move |id| (id == 7).then(|| card(allows))
    }

    #[test]
    fn custom_ids() {
        assert_eq!(Action::parse("a:7"), Some(Action::Allow(7)));
        assert_eq!(Action::parse("q:7:2"), Some(Action::Pick(7, 2)));
        for bad in ["", "a", "a:x", "a:7:1", "q:7", "z:7", "q:7:-1"] {
            assert_eq!(Action::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_owner_answers_what_the_card_offers() {
        assert_eq!(
            check(OWNER, &click("a:7"), waiting(true), false),
            Verdict::Apply(Action::Allow(7))
        );
        assert_eq!(
            check(OWNER, &click("d:7"), waiting(false), false),
            Verdict::Apply(Action::Deny(7))
        );
        assert_eq!(
            check(OWNER, &click("r:7"), waiting(false), true),
            Verdict::Apply(Action::DenyWithReason(7))
        );
    }

    #[test]
    fn everything_else_is_refused() {
        let mut someone = click("a:7");
        someone.user = 2;
        let mut elsewhere = click("a:7");
        elsewhere.guild = Some(11);
        let mut in_dm = click("a:7");
        in_dm.guild = None;
        let mut lookalike = click("a:7");
        lookalike.message = 101;
        let mut edited = click("a:7");
        edited.fingerprint = "other".into();
        let refused = [
            (someone, waiting(true)),
            (elsewhere, waiting(true)),
            (in_dm, waiting(true)),
            (lookalike, waiting(true)),
            (edited, waiting(true)),
            // Allow on a card that offers none (a forged custom id).
            (click("a:7"), waiting(false)),
            // Answered at the desk, or gone.
            (click("a:8"), waiting(true)),
            (click("nope"), waiting(true)),
        ];
        for (c, posted) in refused {
            assert!(
                matches!(check(OWNER, &c, posted, true), Verdict::Refuse(_)),
                "{c:?}"
            );
        }
        // Free text while it is off.
        assert!(matches!(
            check(OWNER, &click("x:7"), waiting(false), false),
            Verdict::Refuse(_)
        ));
    }
}
