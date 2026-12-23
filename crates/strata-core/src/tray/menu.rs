//! `com.canonical.dbusmenu` layouts, as the shell's menu entries.
//!
//! `GetLayout` returns a tree of `(ia{sv}av)`: an entry's id, its
//! properties, and its children. [`node`] reads it, bounded to
//! [`DEPTH_MAX`] levels and [`ENTRIES_MAX`] entries in all (the rest is
//! dropped), and [`entries`] turns the root's children into JSON:
//!
//! ```json
//! {"id": 3, "label": "Mute", "enabled": true, "toggle": "checkmark",
//!  "checked": true, "separator": false, "icon": "theme:audio-volume-muted",
//!  "submenu": false, "children": []}
//! ```
//!
//! `visible: false` entries are left out. `toggle` is `checkmark`, `radio`
//! or `""`. `submenu` is true for a submenu, whose `children` may still be
//! empty when the app fills it in on `AboutToShow`: read it with its id as
//! the parent. Labels are plain text
//! with the `_` mnemonic marks removed. `icon-data` is not shown.

use std::collections::HashMap;

use serde_json::{json, Value};
use zbus::zvariant::{OwnedValue, Value as V};

use super::text;

pub const DEPTH_MAX: usize = 6;
pub const ENTRIES_MAX: usize = 500;

/// A property value, as far as menus go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prop {
    Str(String),
    Bool(bool),
    Int(i64),
    Other,
}

/// One entry, and its children.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub id: i32,
    pub props: HashMap<String, Prop>,
    pub children: Vec<Node>,
}

impl Node {
    fn str(&self, key: &str) -> Option<&str> {
        match self.props.get(key) {
            Some(Prop::Str(s)) => Some(s),
            _ => None,
        }
    }

    fn bool(&self, key: &str, default: bool) -> bool {
        match self.props.get(key) {
            Some(Prop::Bool(b)) => *b,
            _ => default,
        }
    }

    fn int(&self, key: &str) -> Option<i64> {
        match self.props.get(key) {
            Some(Prop::Int(i)) => Some(*i),
            _ => None,
        }
    }
}

fn prop(v: &V<'_>) -> Prop {
    match v {
        V::Value(inner) => prop(inner),
        V::Str(s) => Prop::Str(s.to_string()),
        V::Bool(b) => Prop::Bool(*b),
        V::I32(i) => Prop::Int(i64::from(*i)),
        V::U32(i) => Prop::Int(i64::from(*i)),
        V::I16(i) => Prop::Int(i64::from(*i)),
        V::U16(i) => Prop::Int(i64::from(*i)),
        V::I64(i) => Prop::Int(*i),
        V::U8(i) => Prop::Int(i64::from(*i)),
        _ => Prop::Other,
    }
}

/// The properties of an `a{sv}`, the strings, booleans and integers only.
pub fn props(dict: &HashMap<String, OwnedValue>) -> HashMap<String, Prop> {
    dict.iter()
        .filter(|(k, _)| k.len() <= 64)
        .map(|(k, v)| (k.clone(), prop(v)))
        .filter(|(_, p)| *p != Prop::Other)
        .collect()
}

/// A layout from `GetLayout`'s second value (the root's id, properties and
/// children), bounded as the module docs say.
pub fn root(id: i32, properties: &HashMap<String, OwnedValue>, children: &[OwnedValue]) -> Node {
    let mut budget = ENTRIES_MAX;
    Node {
        id,
        props: props(properties),
        children: children
            .iter()
            .filter_map(|c| node(c, 1, &mut budget))
            .collect(),
    }
}

/// One child (a variant holding `(ia{sv}av)`).
pub fn node(v: &V<'_>, depth: usize, budget: &mut usize) -> Option<Node> {
    if depth > DEPTH_MAX || *budget == 0 {
        return None;
    }
    let s = match v {
        V::Value(inner) => return node(inner, depth, budget),
        V::Structure(s) => s,
        _ => return None,
    };
    let fields = s.fields();
    let (Some(V::I32(id)), Some(V::Dict(dict)), Some(V::Array(kids))) =
        (fields.first(), fields.get(1), fields.get(2))
    else {
        return None;
    };
    *budget -= 1;
    let mut props = HashMap::new();
    for (k, v) in dict.iter() {
        let (V::Str(k), v) = (k, v) else {
            continue;
        };
        if k.len() > 64 {
            continue;
        }
        let p = prop(v);
        if p != Prop::Other {
            props.insert(k.to_string(), p);
        }
    }
    let mut children = Vec::new();
    for kid in kids.iter() {
        if let Some(n) = node(kid, depth + 1, budget) {
            children.push(n);
        }
    }
    Some(Node {
        id: *id,
        props,
        children,
    })
}

/// A label without its mnemonic marks: `_` before a letter goes, `__` is
/// one `_`.
pub fn label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                out.push('_');
            }
        } else {
            out.push(c);
        }
    }
    text(&out)
}

/// The root's children as the shell's entries.
pub fn entries(root: &Node) -> Value {
    Value::Array(root.children.iter().filter_map(entry).collect())
}

fn entry(n: &Node) -> Option<Value> {
    if !n.bool("visible", true) {
        return None;
    }
    let separator = n.str("type") == Some("separator");
    let toggle = n
        .str("toggle-type")
        .filter(|t| matches!(*t, "checkmark" | "radio"))
        .unwrap_or_default();
    let icon = n
        .str("icon-name")
        .and_then(crate::notifications::image::icon_name)
        .map(|i| format!("theme:{i}"))
        .unwrap_or_default();
    let children: Vec<Value> = n.children.iter().filter_map(entry).collect();
    // A submenu the app fills in when it is shown may have no children yet.
    let submenu = !children.is_empty() || n.str("children-display") == Some("submenu");
    Some(json!({
        "id": n.id,
        "label": if separator { String::new() } else { label(n.str("label").unwrap_or_default()) },
        "enabled": n.bool("enabled", true),
        "toggle": toggle,
        "checked": !toggle.is_empty() && n.int("toggle-state") == Some(1),
        "separator": separator,
        "icon": icon,
        "submenu": submenu,
        "children": children,
    }))
}
