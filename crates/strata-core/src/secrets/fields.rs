//! What a `GetSecrets` call asks for, from the connection's settings and
//! NetworkManager's hints. VPN plugins say for themselves ([`super::vpn`]).
//!
//! NetworkManager's hints name the secrets it wants when it knows (an
//! 802.1x password, a SIM's PIN); without any, the setting and its key
//! management say. `x-vpn-message:` hints carry words to show, not keys.

use super::{Field, Plan, Request};

const MESSAGE_HINT: &str = "x-vpn-message:";

/// A secret's label, for people.
pub fn label(key: &str) -> String {
    match key {
        "psk" | "password" | "leap-password" => "Password".into(),
        "pin" => "PIN".into(),
        "private-key-password" | "phase2-private-key-password" => "Private key password".into(),
        "private-key" => "Private key".into(),
        // NetworkManager takes a key, not a passphrase, unless the profile
        // says otherwise (strata's do not).
        k if k.starts_with("wep-key") => {
            "WEP key (5 or 13 characters, or 10 or 26 hex digits)".into()
        }
        k => k.into(),
    }
}

fn field(key: &str) -> Field {
    Field {
        key: key.into(),
        label: label(key),
        secret: true,
    }
}

/// The words in NetworkManager's `x-vpn-message:` hints, or "".
pub fn hint_message(hints: &[String]) -> String {
    hints
        .iter()
        .filter_map(|h| h.strip_prefix(MESSAGE_HINT))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The hints that name secrets.
fn hinted(hints: &[String]) -> Vec<Field> {
    hints
        .iter()
        .filter(|h| !h.is_empty() && !h.starts_with(MESSAGE_HINT))
        .map(|h| field(h))
        .collect()
}

/// A VPN plugin with no auth dialog strata can ask: its password.
pub fn vpn_fallback() -> Plan {
    Plan {
        kind: "vpn",
        fields: vec![field("password")],
        message: String::new(),
    }
}

/// What `request` asks for (not a VPN plugin's: see [`super::vpn`]), or
/// why strata cannot ask.
pub fn plan(request: &Request) -> Result<Plan, String> {
    let c = &request.connection;
    let hinted = hinted(&request.hints);
    let message = hint_message(&request.hints);
    let (kind, fields) = match request.setting.as_str() {
        "802-11-wireless-security" => {
            let fields = match c.key_mgmt.as_str() {
                "" | "wpa-psk" | "sae" => vec![field("psk")],
                "none" if c.auth_alg == "leap" => vec![field("leap-password")],
                "none" => vec![field(&format!("wep-key{}", c.wep_index.min(3)))],
                "owe" => return Err("an OWE network needs no password".into()),
                other => return Err(format!("cannot ask for {other} secrets")),
            };
            ("wifi", if hinted.is_empty() { fields } else { hinted })
        }
        "802-1x" => {
            let fields = if !hinted.is_empty() {
                hinted
            } else if c.eap.iter().any(|m| m == "tls") {
                vec![field("private-key-password")]
            } else {
                vec![field("password")]
            };
            ("8021x", fields)
        }
        "wireguard" => {
            // A peer's preshared key lives in the peer list, which the
            // reply cannot carry as a plain key.
            if hinted.iter().any(|f| f.key.starts_with("peers.")) {
                return Err("cannot ask for a WireGuard peer's key".into());
            }
            (
                "vpn",
                if hinted.is_empty() {
                    vec![field("private-key")]
                } else {
                    hinted
                },
            )
        }
        "vpn" => (
            "vpn",
            if hinted.is_empty() {
                vec![field("password")]
            } else {
                hinted
            },
        ),
        "gsm" | "cdma" | "pppoe" | "adsl" => (
            "other",
            if hinted.is_empty() {
                vec![field("password")]
            } else {
                hinted
            },
        ),
        _ if !hinted.is_empty() => ("other", hinted),
        other => return Err(format!("cannot ask for {other} secrets")),
    };
    Ok(Plan {
        kind,
        fields,
        message,
    })
}
