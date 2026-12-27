//! Compares every response, cover and song with what the TypeScript server answered.

mod support;

use std::collections::HashSet;

use avocado_library::cover_svg;
use avocado_testkit::{Catalog, ENDPOINTS};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use support::{golden, respond};

/// The path and values of the first difference. Numbers are equal by value, so 1 is 1.0.
fn difference(path: &str, expected: &Value, actual: &Value) -> Option<String> {
    match (expected, actual) {
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .find_map(|(key, value)| difference(&format!("{path}.{key}"), value, b.get(key).unwrap_or(&Value::Null)))
            .or_else(|| {
                let extra = b.keys().find(|key| !a.contains_key(*key))?;
                Some(format!("{path}.{extra}: not in the recording, got {}", b[extra]))
            }),
        (Value::Array(a), Value::Array(b)) => {
            let item = a.iter().zip(b).enumerate();
            item.into_iter()
                .find_map(|(i, (a, b))| difference(&format!("{path}[{i}]"), a, b))
                .or_else(|| (a.len() != b.len()).then(|| format!("{path}: expected {} items, got {}", a.len(), b.len())))
        }
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => None,
        _ => (expected != actual).then(|| format!("{path}: expected {expected}, got {actual}")),
    }
}

/// Repeats one request, and tells how the answer differs.
fn replay(catalog: &Catalog, record: &Value) -> Result<(), String> {
    let (endpoint, mut body) = (record["endpoint"].as_str().unwrap(), record["body"].clone());
    // That server was asked in a way that YouTube doesn't understand
    if endpoint == "playlist/get_add_to_playlist"
        && let Some(id) = body.as_object_mut().unwrap().shift_remove("videoId")
    {
        body["videoIds"] = Value::Array(vec![id]);
    }
    let actual = respond(catalog, endpoint, &body);
    let problem = match (record["status"].as_u64().unwrap(), actual) {
        (404, None) => None,
        (404, Some(_)) => Some("expected not found".into()),
        (200, None) => Some("not found".into()),
        (200, Some(actual)) => {
            let mut expected = record["json"].clone();
            let envelope = expected.as_object_mut().unwrap();
            envelope.shift_remove("responseContext").unwrap();
            envelope.shift_remove("trackingParams").unwrap();
            let lines = "/contents/elementRenderer/newElement/type/componentType/model/timedLyricsModel/lyricsData/timedLyricsData";
            match actual.pointer(lines).and_then(Value::as_array) {
                // Lyrics had no times then, but the words are the same
                Some(lines) => {
                    let shelf = &expected["contents"]["sectionListRenderer"]["contents"][0]["musicDescriptionShelfRenderer"];
                    let words = shelf["description"]["runs"][0]["text"].as_str().unwrap().lines().filter(|line| !line.is_empty());
                    let same = words.eq(lines.iter().map(|line| line["lyricLine"].as_str().unwrap()));
                    (!same).then(|| "other words".into())
                }
                None => difference("$", &expected, &actual),
            }
        }
        (status, _) => panic!("unexpected status {status} in the recording"),
    };
    problem.map_or(Ok(()), |problem| Err(format!("{endpoint} {body}\n    {problem}")))
}

fn replay_all(name: &str) -> HashSet<String> {
    let catalog = Catalog::with_entropy(|| 0, || 0.0);
    let mut answered = HashSet::new();
    let mut total = 0;
    let mut failures = Vec::new();
    for record in golden(name) {
        total += 1;
        failures.extend(replay(&catalog, &record).err());
        if record["status"] == 200 {
            answered.insert(record["endpoint"].as_str().unwrap().to_owned());
        }
    }
    assert!(total > 0);
    assert!(failures.is_empty(), "{} of {total} differ:\n{}", failures.len(), failures.join("\n"));
    answered
}

#[test]
fn pages_and_a_session_match_and_use_every_endpoint() {
    let mut answered = replay_all("pages");
    answered.extend(replay_all("session"));
    assert_eq!(answered, ENDPOINTS.iter().map(|&endpoint| endpoint.to_owned()).collect());
}

#[test]
fn covers_match() {
    for record in golden("covers") {
        let id = record["id"].as_str().unwrap();
        assert_eq!(cover_svg(id), record["svg"].as_str().unwrap(), "{id}");
    }
}

fn samples(pcm: &[u8]) -> impl Iterator<Item = i16> {
    pcm.as_chunks().0.iter().map(|&sample| i16::from_le_bytes(sample))
}

#[test]
fn songs_match() {
    let catalog = Catalog::new();
    let (mut bars, mut off_by_one) = (0, 0);
    for record in golden("songs") {
        let id = record["videoId"].as_str().unwrap();
        let song = catalog.song(id).unwrap();
        assert_eq!(song.size(), record["size"].as_u64().unwrap(), "{id}");
        let loudness = record["loudnessDb"].as_f64().unwrap();
        assert!((song.loudness_db() - loudness).abs() < 0.0101, "{id}: expected {loudness} dB, got {}", song.loudness_db());
        for bar in record["bars"].as_array().unwrap() {
            let expected = STANDARD.decode(bar["pcm"].as_str().unwrap()).unwrap();
            let start = 44 + bar["bar"].as_u64().unwrap() * record["barFrames"].as_u64().unwrap() * 4;
            let actual = song.part(start, expected.len());
            assert_eq!(actual.len(), expected.len(), "{id} bar {}", bar["bar"]);
            for (i, (a, b)) in samples(&expected).zip(samples(&actual)).enumerate() {
                assert!(a.abs_diff(b) <= 1, "{id} bar {} sample {i}: expected {a}, got {b}", bar["bar"]);
                off_by_one += usize::from(a != b);
            }
            bars += 1;
        }
    }
    println!("{bars} bars, {off_by_one} samples off by one");
}
