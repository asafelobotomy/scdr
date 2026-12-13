//! Every method on `org.scdr.Daemon1` must be let through by the system bus policy
//! (`data/org.scdr.Daemon1.conf`). The system bus denies method calls by default, so a method
//! missing there is refused for everyone but root before scdrd sees it: uQ Tasks' Priority
//! dialog called `SetAppProfile` for weeks and was always told "AccessDenied".

const DBUS_RS: &str = include_str!("../src/dbus.rs");
const POLICY: &str = include_str!("../data/org.scdr.Daemon1.conf");

/// The interface's methods, as D-Bus names (properties left out).
fn methods() -> Vec<String> {
    let start = DBUS_RS.find("#[zbus::interface(").expect("interface block");
    let body = &DBUS_RS[start..];
    let end = body.find("\n}\n").expect("end of interface block");
    let mut out = Vec::new();
    let mut property = false;
    for line in body[..end].lines().map(str::trim) {
        if line.starts_with("#[zbus(property") {
            property = true;
            continue;
        }
        let rest = line.strip_prefix("async fn ").or_else(|| line.strip_prefix("fn "));
        if let Some(rest) = rest {
            let name = rest.split('(').next().unwrap();
            if !property {
                out.push(name.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect());
            }
            property = false;
        }
    }
    out
}

#[test]
fn every_method_is_allowed_by_the_bus_policy() {
    let methods = methods();
    assert!(methods.len() >= 10, "found only {methods:?}");
    let missing: Vec<_> = methods
        .iter()
        .filter(|m| !POLICY.contains(&format!("send_member=\"{m}\"")))
        .collect();
    assert!(missing.is_empty(), "not in data/org.scdr.Daemon1.conf: {missing:?}");
}
