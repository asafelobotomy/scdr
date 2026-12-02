//! One app's own profile: the plain `{ profile, name }` rule in the settings layer that uQ
//! Settings' Scheduling page and uQ Tasks write for a program. `SetAppProfile` on D-Bus and
//! `scdrctl app` use it, so no client has to rewrite the whole layer to give one program a
//! profile, and every client edits the same rule in the same way. Other rules, including richer
//! ones for the same name, are left as they are.

use serde_json::{Map, Value, json};

/// Whether `name` can be a rule's program name: what comm, exe and argv0 names look like.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return false };
    name.chars().count() <= 64
        && first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || "._+@ -".contains(c))
}

/// A rule this module would have written for `name`: exactly `profile` and `name`, the name a
/// string or a one-name list.
fn plain_rule_for(rule: &Value, name: &str) -> bool {
    let Some(r) = rule.as_object() else { return false };
    if r.len() != 2 || !r.contains_key("profile") {
        return false;
    }
    match r.get("name") {
        Some(Value::String(n)) => n == name,
        Some(Value::Array(a)) => a.len() == 1 && a[0].as_str() == Some(name),
        _ => false,
    }
}

/// The profile the layer's plain rule gives `name`, if it has one.
pub fn profile_of(layer: &Value, name: &str) -> Option<String> {
    layer.get("rule")?.as_array()?.iter().find(|r| plain_rule_for(r, name))?.get("profile")?.as_str().map(str::to_owned)
}

/// `layer` with `name`'s plain rule replaced by one for `profile`, or removed when `profile` is
/// `None` (scdr's own rules and roles decide again). Whether the profile exists is checked when
/// the layer is loaded on top of the other files.
pub fn with_app_profile(layer: &Value, name: &str, profile: Option<&str>) -> Result<Value, String> {
    if !valid_name(name) {
        return Err(format!("\"{name}\" can't be a rule name (letters, digits and . _ + @ - only)"));
    }
    let mut doc = match layer {
        Value::Object(m) => m.clone(),
        Value::Null => Map::new(),
        _ => return Err("the settings layer isn't a table".into()),
    };
    let mut rules = match doc.remove("rule") {
        None => Vec::new(),
        Some(Value::Array(a)) => a,
        Some(_) => return Err("the settings layer's rules aren't a list".into()),
    };
    rules.retain(|r| !plain_rule_for(r, name));
    if let Some(p) = profile {
        rules.push(json!({ "profile": p, "name": name }));
    }
    if !rules.is_empty() {
        doc.insert("rule".into(), Value::Array(rules));
    }
    Ok(Value::Object(doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_only_the_plain_rule() {
        let layer = json!({
            "rule": [
                { "profile": "game", "name": "spotify" },
                { "profile": "build", "name": ["code"] },
                { "profile": "game", "name": "spotify", "parent": "steam" }
            ],
            "roles": { "foreground": "foreground" }
        });
        let out = with_app_profile(&layer, "spotify", Some("background")).unwrap();
        assert_eq!(profile_of(&out, "spotify").as_deref(), Some("background"));
        assert_eq!(profile_of(&out, "code").as_deref(), Some("build"));
        let rules = out["rule"].as_array().unwrap();
        assert_eq!(rules.len(), 3);
        assert_eq!(rules[1]["parent"], "steam");
        assert_eq!(out["roles"]["foreground"], "foreground");
    }

    #[test]
    fn clearing_removes_the_rule_and_an_empty_list() {
        let layer = json!({ "rule": [{ "profile": "game", "name": "spotify" }] });
        let out = with_app_profile(&layer, "spotify", None).unwrap();
        assert!(out.get("rule").is_none());
        assert_eq!(profile_of(&out, "spotify"), None);
        let fresh = with_app_profile(&Value::Null, "kitty", Some("desktop")).unwrap();
        assert_eq!(fresh, json!({ "rule": [{ "profile": "desktop", "name": "kitty" }] }));
    }

    #[test]
    fn refuses_odd_names_and_layers() {
        assert!(with_app_profile(&json!({}), "-rf", Some("game")).is_err());
        assert!(with_app_profile(&json!({}), "a/b", Some("game")).is_err());
        assert!(with_app_profile(&json!({ "rule": 3 }), "kitty", Some("game")).is_err());
        assert!(valid_name("Isolated Web Co"));
        assert!(!valid_name(""));
        assert!(!valid_name(&"x".repeat(65)));
    }
}
