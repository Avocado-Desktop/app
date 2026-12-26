//! `avocado capture`: records real signed-out responses, for the Fixtures source.
use std::{collections::BTreeMap, path::PathBuf};

use anyhow::{Result, bail};
use avocado_innertube::youtube::YouTube;
use serde_json::{Map, Value};

use crate::{
    fixtures::{CAPTURED, Fixture},
    instance::{Paths, write_atomically},
};

/// Tracking and session data: large, useless offline, and tied to the recording session.
const DROP: [&str; 6] =
    ["trackingParams", "clickTrackingParams", "responseContext", "loggingContext", "frameworkUpdates", "videoReporting"];

fn clean(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(clean),
        Value::Object(fields) => {
            fields.retain(|key, _| !DROP.contains(&key.as_str()));
            fields.values_mut().for_each(clean);
        }
        _ => {}
    }
}
/// The first value under `key` that `read` accepts, depth first.
fn first(value: &Value, key: &str, read: &dyn Fn(&Value) -> Option<String>) -> Option<String> {
    match value {
        Value::Array(items) => items.iter().find_map(|item| first(item, key, read)),
        Value::Object(fields) => {
            fields.iter().find_map(|(name, value)| if name == key { read(value) } else { None }.or_else(|| first(value, key, read)))
        }
        _ => None,
    }
}
fn field(value: &Value, key: &str, name: &str) -> Option<String> {
    first(value, key, &|node| node.get(name)?.as_str().map(Into::into))
}
fn page(value: &Value, prefix: &str) -> Option<String> {
    let id = |node: &Value| node.get("browseId")?.as_str().filter(|id| id.starts_with(prefix)).map(Into::into);
    first(value, "browseEndpoint", &id)
}

struct Recorder {
    youtube: YouTube,
    fixtures: Vec<Fixture>,
}
impl Recorder {
    /// Null when it failed: nothing is found in that.
    async fn record(&mut self, endpoint: &str, request: &[(&str, &str)]) -> Value {
        let matches: BTreeMap<String, String> = request.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        let body: Map<String, Value> = matches.iter().map(|(key, value)| (key.clone(), value.as_str().into())).collect();
        let shown: String = Value::Object(body.clone()).to_string().chars().take(90).collect();
        let reply = self.youtube.forward(endpoint, body).await;
        if reply.status != 200 {
            println!("✗ {endpoint} {shown}: {}", reply.status);
            return Value::Null;
        }
        println!("✓ {endpoint} {shown}");
        let mut response = reply.json;
        clean(&mut response);
        self.fixtures.push(Fixture { endpoint: endpoint.into(), matches, response: response.clone() });
        response
    }
    async fn browse(&mut self, id: &str) -> Value {
        self.record("browse", &[("browseId", id)]).await
    }
    fn has_page(&self, id: &str) -> bool {
        self.fixtures.iter().any(|fixture| fixture.matches.get("browseId").is_some_and(|recorded| recorded == id))
    }
}

/// Returns the file it wrote.
pub async fn capture(paths: &Paths, query: &str) -> Result<PathBuf> {
    let mut recorder = Recorder { youtube: YouTube::new(Some(paths.cache.clone())), fixtures: Vec::new() };
    recorder.record("guide", &[]).await;
    let home = recorder.browse("FEmusic_home").await;
    if let Some(continuation) = field(&home, "nextContinuationData", "continuation") {
        recorder.record("browse", &[("continuation", &continuation)]).await;
    }
    recorder.browse("FEmusic_explore").await;
    recorder.record("music/get_search_suggestions", &[("input", query.split(' ').next().unwrap_or(query))]).await;
    let results = recorder.record("search", &[("query", query)]).await;

    if let Some(playlist) = page(&home, "VL") {
        recorder.browse(&playlist).await;
        let queue = recorder.record("next", &[("playlistId", &playlist[2..])]).await;
        if let Some(video_id) = field(&queue, "playlistPanelVideoRenderer", "videoId") {
            // The same song as an endless mix, with the lazy tabs of its player page
            let radio = recorder.record("next", &[("videoId", &video_id), ("playlistId", &format!("RDAMVM{video_id}"))]).await;
            if let Some(continuation) = field(&radio, "nextRadioContinuationData", "continuation") {
                recorder.record("next", &[("continuation", &continuation)]).await;
            }
            for id in [&queue, &radio].iter().flat_map(|response| ["MPLYt", "MPTRt"].map(|prefix| page(response, prefix))).flatten() {
                if !recorder.has_page(&id) {
                    recorder.browse(&id).await;
                }
            }
        }
    }
    for id in ["FEmusic_new_releases", "FEmusic_charts", "FEmusic_moods_and_genres"] {
        recorder.browse(id).await;
    }
    for id in ["UC", "MPREb"].iter().filter_map(|prefix| page(&results, prefix)) {
        recorder.browse(&id).await;
    }

    if recorder.fixtures.is_empty() {
        bail!("nothing was captured; earlier recordings were left alone");
    }
    let path = paths.fixtures().join(CAPTURED);
    write_atomically(&path, &serde_json::to_vec(&recorder.fixtures)?)?;
    println!("Wrote {} responses to {}", recorder.fixtures.len(), path.display());
    Ok(path)
}
