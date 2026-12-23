//! Keys: an app's `preferred_trigger`, a key the shell captured, and a
//! Hyprland bind's modmask and key, all as one [`Trigger`].
//!
//! The XDG shortcuts spec writes a trigger as modifiers and a keysym name
//! joined by `+` (`CTRL+SHIFT+m`, `LOGO+F1`). The shell sends Hyprland's
//! spelling (`CTRL + SHIFT + M`). Both parse here, with or without the
//! spaces, and modifier names in either spelling. Hyprland matches a
//! keysym name without regard to case, so the key is kept as written
//! except a single letter, which is upper-cased to compare.

use std::fmt;

/// Hyprland's modmask bits (`hyprctl -j binds`).
pub const SHIFT: u32 = 1;
pub const CTRL: u32 = 4;
pub const ALT: u32 = 8;
pub const SUPER: u32 = 64;

/// In the order Hyprland's own config writes them.
const MODS: [(u32, &str, &str); 4] = [
    (SUPER, "SUPER", "Super"),
    (CTRL, "CTRL", "Ctrl"),
    (ALT, "ALT", "Alt"),
    (SHIFT, "SHIFT", "Shift"),
];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Trigger {
    pub mods: u32,
    /// A keysym name: letters, digits and `_` only.
    pub key: String,
}

/// Why a key cannot be a shortcut's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    /// Not a trigger at all (empty, an unknown modifier, odd characters).
    Unreadable,
    /// The key is itself a modifier (`Shift_L`).
    Modifier,
    /// A key that types (a letter, a digit, space) with no modifier, or
    /// only Shift: it would be taken from every app's typing.
    Bare,
}

impl Invalid {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            Self::Modifier => "modifier",
            Self::Bare => "bare",
        }
    }
}

fn modifier(name: &str) -> Option<u32> {
    match name.to_ascii_uppercase().as_str() {
        "SUPER" | "LOGO" | "META" | "WIN" | "MOD4" => Some(SUPER),
        "CTRL" | "CONTROL" => Some(CTRL),
        "ALT" | "MOD1" => Some(ALT),
        "SHIFT" => Some(SHIFT),
        _ => None,
    }
}

/// Keysym names of the modifier keys themselves.
fn is_modifier_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    [
        "shift_l",
        "shift_r",
        "control_l",
        "control_r",
        "alt_l",
        "alt_r",
        "super_l",
        "super_r",
        "meta_l",
        "meta_r",
        "hyper_l",
        "hyper_r",
        "iso_level3_shift",
        "iso_level5_shift",
        "caps_lock",
        "num_lock",
    ]
    .contains(&k.as_str())
}

/// Keys that type something, which need a modifier other than Shift.
fn types(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.chars().count() == 1
        || [
            "space",
            "return",
            "tab",
            "backspace",
            "escape",
            "delete",
            "minus",
            "equal",
            "comma",
            "period",
            "slash",
            "backslash",
            "semicolon",
            "apostrophe",
            "grave",
            "bracketleft",
            "bracketright",
            "left",
            "right",
            "up",
            "down",
            "home",
            "end",
            "prior",
            "next",
            "insert",
        ]
        .contains(&k.as_str())
}

fn normal_key(key: &str) -> String {
    if key.chars().count() == 1 {
        key.to_ascii_uppercase()
    } else {
        key.to_owned()
    }
}

impl Trigger {
    /// Parses either spelling, and checks it can be a shortcut's.
    pub fn parse(text: &str) -> Result<Self, Invalid> {
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (key, mods) = parts.split_last().ok_or(Invalid::Unreadable)?;
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(Invalid::Unreadable);
        }
        let mut mask = 0;
        for m in mods {
            mask |= modifier(m).ok_or(Invalid::Unreadable)?;
        }
        let trigger = Self {
            mods: mask,
            key: normal_key(key),
        };
        trigger.check()?;
        Ok(trigger)
    }

    fn check(&self) -> Result<(), Invalid> {
        if is_modifier_key(&self.key) {
            return Err(Invalid::Modifier);
        }
        if self.mods & !SHIFT == 0 && types(&self.key) {
            return Err(Invalid::Bare);
        }
        Ok(())
    }

    /// Hyprland's Lua combo: `SUPER + CTRL + M`.
    pub fn combo(&self) -> String {
        let mut parts: Vec<&str> = MODS
            .iter()
            .filter(|(bit, ..)| self.mods & bit != 0)
            .map(|(_, name, _)| *name)
            .collect();
        parts.push(&self.key);
        parts.join(" + ")
    }

    /// For people (and the portal's `trigger_description`): `Ctrl+Shift+M`.
    pub fn display(&self) -> String {
        let mut parts: Vec<String> = MODS
            .iter()
            .filter(|(bit, ..)| self.mods & bit != 0)
            .map(|(.., name)| (*name).to_owned())
            .collect();
        parts.push(self.key.clone());
        parts.join("+")
    }

    /// Whether a Hyprland bind on `modmask` and `key` takes this key.
    /// `ignore_mods` binds take their key whatever is held.
    pub fn taken_by(&self, modmask: u32, key: &str, ignore_mods: bool) -> bool {
        // Caps Lock and Num Lock (2, 16) never count, as in Hyprland.
        let mask = modmask & !(2 | 16);
        (ignore_mods || mask == self.mods) && normal_key(key).eq_ignore_ascii_case(&self.key)
    }
}

impl fmt::Display for Trigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_spellings() {
        let a = Trigger::parse("CTRL+SHIFT+m").unwrap();
        let b = Trigger::parse("CTRL + SHIFT + M").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.mods, CTRL | SHIFT);
        assert_eq!(a.key, "M");
        assert_eq!(a.combo(), "CTRL + SHIFT + M");
        assert_eq!(a.display(), "Ctrl+Shift+M");
        let logo = Trigger::parse("LOGO+F1").unwrap();
        assert_eq!(logo.combo(), "SUPER + F1");
        // Modifier order does not matter; the output order is Hyprland's.
        assert_eq!(
            Trigger::parse("shift+alt+super+ctrl+x").unwrap().combo(),
            "SUPER + CTRL + ALT + SHIFT + X"
        );
    }

    #[test]
    fn keeps_named_keys() {
        let t = Trigger::parse("XF86AudioMicMute").unwrap();
        assert_eq!((t.mods, t.key.as_str()), (0, "XF86AudioMicMute"));
        assert_eq!(t.combo(), "XF86AudioMicMute");
        assert!(Trigger::parse("F13").is_ok());
        assert_eq!(Trigger::parse("ALT+grave").unwrap().key, "grave");
    }

    #[test]
    fn refuses_what_cannot_be_a_shortcut() {
        assert_eq!(Trigger::parse(""), Err(Invalid::Unreadable));
        assert_eq!(Trigger::parse("CTRL+"), Err(Invalid::Unreadable));
        assert_eq!(Trigger::parse("HYPER+M"), Err(Invalid::Unreadable));
        assert_eq!(Trigger::parse("CTRL+\"m"), Err(Invalid::Unreadable));
        assert_eq!(Trigger::parse("CTRL+a b"), Err(Invalid::Unreadable));
        assert_eq!(Trigger::parse("CTRL+Shift_L"), Err(Invalid::Modifier));
        assert_eq!(Trigger::parse("m"), Err(Invalid::Bare));
        assert_eq!(Trigger::parse("SHIFT+m"), Err(Invalid::Bare));
        assert_eq!(Trigger::parse("space"), Err(Invalid::Bare));
        assert!(Trigger::parse("SHIFT+F2").is_ok());
    }

    #[test]
    fn matches_hyprland_binds() {
        let t = Trigger::parse("SUPER+m").unwrap();
        assert!(t.taken_by(SUPER, "M", false));
        assert!(t.taken_by(SUPER, "m", false));
        // Num Lock held when the bind was read makes no difference.
        assert!(t.taken_by(SUPER | 16, "M", false));
        assert!(!t.taken_by(SUPER | SHIFT, "M", false));
        assert!(!t.taken_by(SUPER, "N", false));
        assert!(t.taken_by(0, "M", true));
    }
}
