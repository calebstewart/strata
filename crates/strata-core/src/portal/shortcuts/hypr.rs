//! The runtime binds, through Hyprland's request socket: `j/binds` to read
//! the keymap, and `eval` (Lua) to bind, unbind and capture.
//!
//! `hl.unbind(combo)` removes every bind on the combo, so it is only sent
//! while the bind there is still the shortcut's own (read back first): a key a nix bind
//! took after a reload is never unbound from it.
//!
//! **Capture.** While the shell takes a new key, Hyprland is put in the
//! `strata-capture` submap, so a combo like Super+Q reaches the card rather
//! than closing a window. Hyprland refuses a submap with no binds, so it
//! has one: Escape (not consumed, so the card sees it too) leaves it. It is
//! defined the first time it is needed after a (re)load, never twice.

use serde::Deserialize;

use super::keys::Trigger;
use super::{Binder, BoxFuture, LiveBind, APP};
use crate::hypr::Hypr;

pub const CAPTURE_SUBMAP: &str = "strata-capture";

pub struct Hyprland(pub Hypr);

#[derive(Deserialize)]
struct RawBind {
    #[serde(default)]
    modmask: u32,
    #[serde(default)]
    key: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    submap: String,
    #[serde(default)]
    ignore_mods: bool,
    #[serde(default)]
    mouse: bool,
}

/// `hyprctl -j binds`, keyboard binds only.
pub fn parse_binds(reply: &str) -> Result<Vec<LiveBind>, String> {
    let raw: Vec<RawBind> =
        serde_json::from_str(reply).map_err(|e| format!("unexpected binds reply: {e}"))?;
    Ok(raw
        .into_iter()
        .filter(|b| !b.mouse && !b.key.is_empty())
        .map(|b| LiveBind {
            modmask: b.modmask,
            key: b.key,
            description: b.description,
            submap: b.submap,
            ignore_mods: b.ignore_mods,
        })
        .collect())
}

/// A Lua string literal.
pub fn lua_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn bind_lua(name: u64, trigger: &Trigger, description: &str) -> String {
    format!(
        "hl.bind({}, hl.dsp.global({}), {{ description = {} }})",
        lua_str(&trigger.combo()),
        lua_str(&format!("{APP}:{name}")),
        lua_str(description)
    )
}

pub fn unbind_lua(trigger: &Trigger) -> String {
    format!("hl.unbind({})", lua_str(&trigger.combo()))
}

pub fn define_capture_lua() -> String {
    format!(
        "hl.define_submap({}, function() hl.bind(\"Escape\", hl.dsp.submap(\"reset\"), {{ non_consuming = true, description = \"strata:capture-exit\" }}) end)",
        lua_str(CAPTURE_SUBMAP)
    )
}

pub fn submap_lua(on: bool) -> String {
    format!(
        "hl.dispatch(hl.dsp.submap({}))",
        lua_str(if on { CAPTURE_SUBMAP } else { "reset" })
    )
}

impl Hyprland {
    async fn eval(&self, code: &str) -> Result<(), String> {
        tracing::debug!("eval {code}");
        let reply = self
            .0
            .request(&format!("eval {code}"))
            .await
            .map_err(|e| e.to_string())?;
        if reply.trim() == "ok" {
            Ok(())
        } else {
            Err(reply.trim().to_owned())
        }
    }

    async fn read(&self) -> Result<Vec<LiveBind>, String> {
        let reply = self.0.request("j/binds").await.map_err(|e| e.to_string())?;
        parse_binds(&reply)
    }
}

impl Binder for Hyprland {
    fn binds(&self) -> BoxFuture<'_, Result<Vec<LiveBind>, String>> {
        Box::pin(self.read())
    }

    fn bind<'a>(
        &'a self,
        name: u64,
        trigger: &'a Trigger,
        description: &'a str,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.eval(&bind_lua(name, trigger, description)).await })
    }

    fn unbind<'a>(&'a self, name: u64, trigger: &'a Trigger) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let live = self.read().await?;
            let ours = live.iter().any(|b| {
                b.submap.is_empty()
                    && b.ours() == Some(name)
                    && trigger.taken_by(b.modmask, &b.key, false)
            });
            if !ours {
                return Ok(());
            }
            self.eval(&unbind_lua(trigger)).await
        })
    }

    fn capture(&self, on: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if on {
                let defined = self
                    .read()
                    .await?
                    .iter()
                    .any(|b| b.submap == CAPTURE_SUBMAP);
                if !defined {
                    self.eval(&define_capture_lua()).await?;
                }
            }
            self.eval(&submap_lua(on)).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_lua() {
        let t = Trigger::parse("CTRL+SHIFT+m").unwrap();
        assert_eq!(
            bind_lua(7, &t, "strata-apps:7:org.signal.Signal/ptt"),
            r#"hl.bind("CTRL + SHIFT + M", hl.dsp.global("strata-apps:7"), { description = "strata-apps:7:org.signal.Signal/ptt" })"#
        );
        assert_eq!(unbind_lua(&t), r#"hl.unbind("CTRL + SHIFT + M")"#);
        assert_eq!(
            submap_lua(true),
            r#"hl.dispatch(hl.dsp.submap("strata-capture"))"#
        );
        assert_eq!(submap_lua(false), r#"hl.dispatch(hl.dsp.submap("reset"))"#);
        // An app's id or shortcut id cannot end the string.
        assert_eq!(lua_str("a\"b\\"), r#""a\"b\\""#);
    }

    #[test]
    fn reads_binds() {
        // Trimmed from `hyprctl -j binds` on Hyprland 0.57.2.
        let reply = r#"[
          {"locked": false, "mouse": false, "release": false, "repeat": false, "longPress": false,
           "non_consuming": false, "auto_consuming": false, "has_description": true, "modmask": 64,
           "submap": "", "submap_universal": "false", "key": "Q", "keycode": 0, "catch_all": false,
           "description": "strata:close-window", "allow_input_capture": false,
           "dispatcher": "HL.Dispatcher(window.close)", "arg": "3", "ignore_mods": false},
          {"mouse": true, "modmask": 64, "key": "mouse:272", "description": "", "submap": ""},
          {"modmask": 0, "key": "Alt_L", "ignore_mods": true, "description": "strata:overlay", "submap": ""}
        ]"#;
        let binds = parse_binds(reply).unwrap();
        assert_eq!(binds.len(), 2);
        assert_eq!(binds[0].description, "strata:close-window");
        assert_eq!((binds[0].modmask, binds[0].key.as_str()), (64, "Q"));
        assert!(binds[1].ignore_mods);
    }
}
