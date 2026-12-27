//! Who the site takes us for. That comes from the site itself, unlike the version we claim to be.
use serde_json::Value;

pub const CLIENT_NAME: &str = "WEB_REMIX";
pub const CLIENT_ID: u64 = 67;
/// Answers depend on it, so it is one that this app was tested with, and stays until somebody changes it here. Before that, run
/// `cargo test -p avocado-innertube -- --ignored` with the new one, which `INNERTUBE_CLIENT_VERSION` in the site's page tells.
pub const CLIENT_VERSION: &str = "1.20261213.16.00";

#[derive(Debug, PartialEq, Eq)]
pub struct Session {
    pub visitor_data: String,
    /// Of who is signed in.
    pub identity: Option<Identity>,
}
/// How the site refers to a login.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// Which of the logins in the same browser.
    pub index: String,
    pub user: Option<String>,
}

impl Session {
    /// The page of the site itself says who is signed in: `ytcfg.set({…});`, several times. `None` when it has changed shape.
    pub fn of_page(html: &str) -> Option<Self> {
        let mut config = serde_json::Map::new();
        for part in html.split("ytcfg.set(").skip(1) {
            let mut values = serde_json::Deserializer::from_str(part).into_iter::<Value>();
            if let Some(Ok(Value::Object(some))) = values.next() {
                config.extend(some);
            }
        }
        let text = |name: &str| config.get(name)?.as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        let identity = (config.get("LOGGED_IN")? == true).then(|| Identity {
            index: config.get("SESSION_INDEX").map_or("0".into(), |index| index.as_str().map_or(index.to_string(), Into::into)),
            // `channel||user`, and the user first if there is no channel
            user: text("USER_SESSION_ID").or_else(|| {
                let id = text("DATASYNC_ID")?;
                let (first, second) = id.split_once("||")?;
                Some(if second.is_empty() { first } else { second }.into())
            }),
        });
        // Which of the two there is depends on who asks
        let context = || Some(config.get("INNERTUBE_CONTEXT")?.pointer("/client/visitorData")?.as_str()?.to_owned());
        let visitor_data = text("VISITOR_DATA").or_else(context)?;
        Some(Self { visitor_data, identity })
    }

    /// `sw.js_data` is what the site's service worker boots from: positional arrays behind an anti-JSON prefix.
    /// `None` when it has changed shape.
    pub fn parse(source: &str) -> Option<Self> {
        let source = source.strip_prefix(")]}'").unwrap_or(source);
        let data: Value = serde_json::from_str(source).ok()?;
        let device = data.pointer("/0/2/0/0")?;
        let id = device.get(15)?;
        let known = id.as_u64() == Some(CLIENT_ID) || id.as_str() == Some("67");
        let visitor_data = device.get(13)?.as_str()?.to_owned();
        known.then_some(Self { visitor_data, identity: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn boot(id: Value) -> String {
        let mut device = vec![Value::Null; 13];
        device.extend([json!("visitor"), json!("agent"), id]);
        format!(")]}}'\n\n{}", json!([["yt.sw.adr", null, [[device]]]]))
    }

    #[test]
    fn the_client_is_found_in_the_sites_own_data() {
        let expected = Session { visitor_data: "visitor".into(), identity: None };
        let found = Session::parse(&boot(json!(67)));
        assert_eq!(found, Some(expected));
    }

    #[test]
    fn the_page_says_who_is_signed_in() {
        let page = |more: &str| {
            format!(
                r#"<script>ytcfg.set({{"VISITOR_DATA":"v","LOGGED_IN":false}});</script>
                <script>ytcfg.set('x', 1); ytcfg.set({{"a":"}});"}}); ytcfg.set({more});</script>"#
            )
        };
        let identity = |more: &str| Session::of_page(&page(more)).unwrap().identity;
        assert_eq!(identity("{}"), None);
        let user = |index: &str| Some(Identity { index: index.into(), user: Some("42".into()) });
        assert_eq!(identity(r#"{"LOGGED_IN":true,"SESSION_INDEX":"1","DATASYNC_ID":"42||"}"#), user("1"));
        assert_eq!(identity(r#"{"LOGGED_IN":true,"SESSION_INDEX":0,"DATASYNC_ID":"7||42"}"#), user("0"));
        assert_eq!(identity(r#"{"LOGGED_IN":true,"USER_SESSION_ID":"42"}"#), user("0"));
        let other = r#"ytcfg.set({"LOGGED_IN":false,"INNERTUBE_CONTEXT":{"client":{"visitorData":"w"}}});"#;
        assert_eq!(Session::of_page(other).unwrap().visitor_data, "w");
        assert_eq!(Session::of_page("<html>"), None);
    }

    #[test]
    fn a_changed_shape_is_noticed() {
        for source in [")]}'\n[[\"yt.sw.adr\",null,[[[]]]]]".to_owned(), boot(json!(1)), "<html>".to_owned()] {
            assert_eq!(Session::parse(&source), None, "{source}");
        }
    }
}
