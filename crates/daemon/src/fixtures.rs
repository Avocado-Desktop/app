//! Replays recorded responses.
use std::{collections::BTreeMap, fs, path::Path, time::SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// One recorded exchange. `matches` holds the request fields that identify it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fixture {
    pub endpoint: String,
    #[serde(rename = "match")]
    pub matches: BTreeMap<String, String>,
    pub response: Value,
}

pub const CAPTURED: &str = "captured.json";
/// Optional signed-in recordings. They win over the logged-out ones for the same request.
const FILES: [&str; 2] = ["account.json", CAPTURED];

#[derive(Default)]
pub struct Fixtures {
    recorded: Vec<Fixture>,
    read_at: Option<[Option<SystemTime>; 2]>,
}

fn normal(value: Option<&Value>) -> String {
    let text = match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    };
    text.trim().to_lowercase()
}

fn find<'a>(fixtures: &'a [Fixture], endpoint: &str, body: &Map<String, Value>) -> Option<&'a Value> {
    // `params` on home, category and search requests selects different content. Elsewhere it is only a hint.
    let strict = endpoint == "search" || (endpoint == "browse" && normal(body.get("browseId")).starts_with("femusic_"));
    let same = |fixture: &Fixture, key: &str| {
        normal(body.get(key)) == fixture.matches.get(key).map(|value| value.trim().to_lowercase()).unwrap_or_default()
    };
    let fits = |f: &&Fixture| f.endpoint == endpoint && f.matches.keys().all(|key| same(f, key)) && (!strict || same(f, "params"));
    fixtures.iter().find(fits).map(|fixture| &fixture.response)
}

impl Fixtures {
    /// Reads the files again when they changed.
    pub fn refresh(&mut self, folder: &Path) {
        let changed = FILES.map(|file| fs::metadata(folder.join(file)).and_then(|file| file.modified()).ok());
        if self.read_at == Some(changed) {
            return;
        }
        self.read_at = Some(changed);
        self.recorded = FILES.iter().flat_map(|file| read(&folder.join(file))).collect();
        tracing::info!("{} recorded responses in {}", self.recorded.len(), folder.display());
    }
    /// A page that wasn't recorded says so. None for queues and anything that writes: the client shows the error.
    pub fn respond(&self, endpoint: &str, body: &Map<String, Value>) -> Option<Value> {
        if let Some(found) = find(&self.recorded, endpoint, body) {
            return Some(found.clone());
        }
        let mut request = body.clone();
        request.shift_remove("context");
        let request: String = Value::Object(request).to_string().chars().take(160).collect();
        let message = json!({ "messageRenderer": { "text": { "runs": [{ "text": format!("Not captured: {endpoint} {request}") }] } } });
        let list = json!({ "sectionListRenderer": { "contents": [message] } });
        let tabs = json!({ "tabs": [{ "tabRenderer": { "content": list } }] });
        let browse_id = body.get("browseId").and_then(Value::as_str).unwrap_or_default();
        match endpoint {
            "guide" => Some(json!({ "items": [] })),
            "music/get_search_suggestions" => Some(json!({})),
            "search" => Some(json!({ "contents": { "tabbedSearchResultsRenderer": tabs } })),
            "browse" if body.contains_key("continuation") => {
                Some(json!({ "continuationContents": { "sectionListContinuation": { "contents": [message] } } }))
            }
            "browse" if browse_id.starts_with("MPLYt") || browse_id.starts_with("MPTRt") => Some(json!({ "contents": list })),
            "browse" => Some(json!({ "contents": { "singleColumnBrowseResultsRenderer": tabs } })),
            _ => None,
        }
    }
}
fn read(path: &Path) -> Vec<Fixture> {
    let Ok(json) = fs::read(path) else { return Vec::new() };
    serde_json::from_slice::<Vec<Fixture>>(&json)
        .inspect_err(|error| tracing::warn!("{} is not a recording: {error}", path.display()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_respects_params_only_where_they_select_content() {
        let fixture = |endpoint: &str, matches: [(&str, &str); 1], response: &str| Fixture {
            endpoint: endpoint.into(),
            matches: matches.map(|(k, v)| (k.into(), v.into())).into(),
            response: response.into(),
        };
        let fixtures = [
            fixture("browse", [("browseId", "FEmusic_home")], "home"),
            fixture("browse", [("browseId", "VLX")], "playlist"),
            fixture("search", [("query", "daft punk")], "search"),
        ];
        let found = |endpoint: &str, body: Value| find(&fixtures, endpoint, body.as_object().unwrap()).and_then(Value::as_str);
        assert_eq!(found("browse", json!({ "browseId": "FEmusic_home" })), Some("home"));
        assert_eq!(found("browse", json!({ "browseId": "FEmusic_home", "params": "chip" })), None);
        assert_eq!(found("browse", json!({ "browseId": "VLX", "params": "hint" })), Some("playlist"));
        assert_eq!(found("search", json!({ "query": " Daft Punk " })), Some("search"));
    }

    #[test]
    fn what_is_missing_is_said() {
        let body = json!({ "context": {}, "browseId": "VLmissing" });
        let response = Fixtures::default().respond("browse", body.as_object().unwrap()).unwrap().to_string();
        assert!(response.contains("Not captured: browse {\\\"browseId\\\":\\\"VLmissing\\\"}"), "{response}");
        assert!(Fixtures::default().respond("next", body.as_object().unwrap()).is_none());
    }
}
