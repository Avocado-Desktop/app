//! What identifies the client comes from the site itself, so it follows YouTube's releases.
use serde_json::Value;

pub const CLIENT_NAME: &str = "WEB_REMIX";
pub const CLIENT_ID: u64 = 67;

#[derive(Debug, PartialEq, Eq)]
pub struct Session {
    pub version: String,
    pub visitor_data: String,
}

impl Session {
    /// `sw.js_data` is what the site's service worker boots from: positional arrays behind an anti-JSON prefix.
    /// `None` when it has changed shape.
    pub fn parse(source: &str) -> Option<Self> {
        let source = source.strip_prefix(")]}'").unwrap_or(source);
        let data: Value = serde_json::from_str(source).ok()?;
        let device = data.pointer("/0/2/0/0")?;
        let id = device.get(15)?;
        let known = id.as_u64() == Some(CLIENT_ID) || id.as_str() == Some("67");
        let version = device.get(16)?.as_str()?;
        let mut parts = version.split('.');
        let numeric = parts.all(|it| !it.is_empty() && it.bytes().all(|b| b.is_ascii_digit()));
        (known && numeric && version.contains('.'))
            .then_some(Self { version: version.to_owned(), visitor_data: device.get(13)?.as_str()?.to_owned() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn boot(id: Value, version: &str) -> String {
        let mut device = vec![Value::Null; 13];
        device.extend([json!("visitor"), json!("agent"), id, json!(version)]);
        format!(")]}}'\n\n{}", json!([["yt.sw.adr", null, [[device]]]]))
    }

    #[test]
    fn the_client_is_found_in_the_sites_own_data() {
        let expected = Session { version: "1.20260102.03.00".into(), visitor_data: "visitor".into() };
        let found = Session::parse(&boot(json!(67), "1.20260102.03.00"));
        assert_eq!(found, Some(expected));
    }

    #[test]
    fn a_changed_shape_is_noticed() {
        for source in [
            ")]}'\n[[\"yt.sw.adr\",null,[[[]]]]]".to_owned(),
            boot(json!(1), "1.2"),
            boot(json!(67), "1"),
            boot(json!(67), "1..2"),
            "<html>".to_owned(),
        ] {
            assert_eq!(Session::parse(&source), None, "{source}");
        }
    }
}
