use serde_json::{Map, Value};

/// What a like is about: a song, or else a playlist or album.
#[derive(Debug, Clone, Copy, Default)]
pub struct Target<'a> {
    pub video_id: Option<&'a str>,
    pub playlist_id: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistAction<'a> {
    AddVideo(&'a str),
    RemoveVideo(&'a str),
    SetName(&'a str),
    SetDescription(&'a str),
}

/// A request from outside: every field may be missing or of the wrong type.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a>(pub &'a Map<String, Value>);

impl<'a> Request<'a> {
    /// Empty text counts as missing.
    pub fn text(self, field: &str) -> Option<&'a str> {
        self.0.get(field)?.as_str().filter(|text| !text.is_empty())
    }

    pub fn texts(self, field: &str) -> Vec<&'a str> {
        self.list(field).iter().filter_map(Value::as_str).collect()
    }

    fn list(self, field: &str) -> &'a [Value] {
        self.0.get(field).and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    /// The song or list that the request itself names.
    pub fn itself(self) -> Target<'a> {
        Target { video_id: self.text("videoId"), playlist_id: self.text("playlistId") }
    }

    /// What is to be rated.
    pub fn target(self) -> Target<'a> {
        self.0.get("target").and_then(Value::as_object).map(|target| Request(target).itself()).unwrap_or_default()
    }

    /// Drops malformed edits instead of trusting the client's JSON.
    pub fn playlist_actions(self) -> Vec<PlaylistAction<'a>> {
        let action = |value: &'a Value| {
            let text = |field: &str| value.get(field)?.as_str();
            Some(match text("action")? {
                "ACTION_ADD_VIDEO" => PlaylistAction::AddVideo(text("addedVideoId")?),
                "ACTION_REMOVE_VIDEO" => PlaylistAction::RemoveVideo(text("removedVideoId")?),
                "ACTION_SET_PLAYLIST_NAME" => PlaylistAction::SetName(text("playlistName")?),
                "ACTION_SET_PLAYLIST_DESCRIPTION" => PlaylistAction::SetDescription(text("playlistDescription")?),
                _ => return None,
            })
        };
        self.list("actions").iter().filter_map(action).collect()
    }
}
