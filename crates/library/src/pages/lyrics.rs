use serde_json::{Value, json};

use crate::build::atoms::text;
use crate::build::containers::section_list;

/// Start and end in milliseconds, and the words.
pub type Line = (u64, u64, String);

pub fn timed_lyrics(lines: &[Line], source: &str) -> Value {
    let line = |(start, end, words): &Line| json!({ "lyricLine": words, "cueRange": { "startTimeMilliseconds": start.to_string(), "endTimeMilliseconds": end.to_string() } });
    let data = json!({ "timedLyricsData": lines.iter().map(line).collect::<Vec<_>>(), "sourceMessage": source });
    let model = json!({ "timedLyricsModel": { "lyricsData": data } });
    json!({ "contents": { "elementRenderer": { "newElement": { "type": { "componentType": { "model": model } } } } } })
}

pub fn plain_lyrics(words: &str, source: &str) -> Value {
    let shelf = json!({ "musicDescriptionShelfRenderer": {
        "description": text(words),
        "maxCollapsedLines": 0,
        "footer": text(source),
    } });
    json!({ "contents": section_list(vec![shelf]) })
}
