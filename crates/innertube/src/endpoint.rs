//! What the client should do on click.
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::{ButtonRenderer, Only, Text, lenient::data};

data! {
    BrowseEndpoint { browse_id: String, params: Option<String> }
    SearchEndpoint { query: String, params: Option<String> }
    UrlEndpoint { url: String }
    LikeEndpoint { status: LikeStatus, target: LikeTarget }
    ChannelsEndpoint { channel_ids: Vec<String>, params: Option<String> }
    QueueAddEndpoint { queue_target: LikeTarget, queue_insert_position: String }
    QueueUpdateCommand { fetch_contents_command: Option<Box<Endpoint>> }
    PlaylistRef { playlist_id: String }
    CreatePlaylistEndpoint { video_ids: Vec<String> }
    ShareEntityEndpoint { serialized_share_entity: String }
    FeedbackEndpoint { feedback_token: String }
    ModalEndpoint { modal: Modal }
    Modal { modal_with_title_and_button_renderer: Option<Prompt> }
    ConfirmDialogEndpoint { content: ConfirmDialog }
    ConfirmDialog { confirm_dialog_renderer: Question }
    /// Asked before something that can't be undone.
    Question {
        title: Option<Text>, dialog_messages: Vec<Text>, confirm_endpoint: Option<Endpoint>, confirm_button: Option<Only<ButtonRenderer>>,
    }
    /// Usually an invitation to sign in.
    Prompt { title: Option<Text>, content: Option<Text>, button: Option<Only<ButtonRenderer>> }
}

impl Question {
    /// What a yes does.
    pub fn action(&self) -> Option<&Endpoint> {
        self.confirm_endpoint.as_ref().or_else(|| self.confirm_button.as_deref()?.action())
    }
}
impl QueueAddEndpoint {
    pub fn plays_next(&self) -> bool {
        self.queue_insert_position == "INSERT_AFTER_CURRENT_VIDEO"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WatchEndpoint {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LikeStatus {
    Like,
    Dislike,
    #[default]
    Indifferent,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LikeTarget {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<String>,
}

/// An object holding one `*Endpoint` key, next to tracking data. The real format has dozens; these are the ones with a meaning here.
#[derive(Debug, Clone, PartialEq)]
pub enum Endpoint {
    Browse(BrowseEndpoint),
    Search(SearchEndpoint),
    Modal(Box<ModalEndpoint>),
    Confirm(Box<Question>),
    Watch(WatchEndpoint),
    WatchPlaylist(WatchEndpoint),
    Url(UrlEndpoint),
    Like(LikeEndpoint),
    Subscribe(ChannelsEndpoint),
    Unsubscribe(ChannelsEndpoint),
    QueueAdd(QueueAddEndpoint),
    RemoveFromQueue,
    QueueUpdate(QueueUpdateCommand),
    SaveQueue,
    AddToPlaylist(LikeTarget),
    CreatePlaylist(CreatePlaylistEndpoint),
    EditPlaylistDetails(PlaylistRef),
    DeletePlaylist(PlaylistRef),
    /// Sent back as it came.
    PlaylistEdit(Value),
    Share(ShareEntityEndpoint),
    /// What only YouTube knows the meaning of, such as saving an album to an account's library.
    Feedback(FeedbackEndpoint),
    SignIn,
    Unknown(String),
}

impl Endpoint {
    /// In order of rank, for objects with several: pages first, and a signed-out prompt before the action it stands in for.
    fn from_map(mut map: Map<String, Value>) -> Self {
        fn read<T: for<'de> Deserialize<'de> + Default>(value: Value) -> T {
            T::deserialize(value).unwrap_or_else(|error| {
                crate::lenient::note(format!("{}: {error}", std::any::type_name::<T>()));
                T::default()
            })
        }
        let mut take = |key: &str| map.remove(key).filter(|value| !value.is_null());
        if let Some(v) = take("browseEndpoint") {
            return Self::Browse(read(v));
        }
        if let Some(v) = take("searchEndpoint") {
            return Self::Search(read(v));
        }
        if let Some(v) = take("modalEndpoint") {
            return Self::Modal(read(v));
        }
        if let Some(v) = take("confirmDialogEndpoint") {
            return Self::Confirm(Box::new(read::<ConfirmDialogEndpoint>(v).content.confirm_dialog_renderer));
        }
        // Among other things, a signal can stand for a question
        if let Some(v) = take("signalServiceEndpoint") {
            let actions = v.get("actions").and_then(Value::as_array);
            let question = actions.into_iter().flatten().find_map(|it| it.pointer("/openPopupAction/popup/confirmDialogRenderer"));
            return match question {
                Some(question) => Self::Confirm(Box::new(read(question.clone()))),
                None => Self::Unknown("signalServiceEndpoint".into()),
            };
        }
        if let Some(v) = take("watchEndpoint") {
            return Self::Watch(read(v));
        }
        if let Some(v) = take("watchPlaylistEndpoint") {
            return Self::WatchPlaylist(read(v));
        }
        if let Some(v) = take("urlEndpoint") {
            return Self::Url(read(v));
        }
        if let Some(v) = take("likeEndpoint") {
            return Self::Like(read(v));
        }
        if let Some(v) = take("subscribeEndpoint") {
            return Self::Subscribe(read(v));
        }
        if let Some(v) = take("unsubscribeEndpoint") {
            return Self::Unsubscribe(read(v));
        }
        if let Some(v) = take("queueAddEndpoint") {
            return Self::QueueAdd(read(v));
        }
        if take("removeFromQueueEndpoint").is_some() {
            return Self::RemoveFromQueue;
        }
        if let Some(v) = take("queueUpdateCommand") {
            return Self::QueueUpdate(read(v));
        }
        if take("saveQueueToPlaylistCommand").is_some() {
            return Self::SaveQueue;
        }
        if let Some(v) = take("addToPlaylistEndpoint") {
            return Self::AddToPlaylist(read(v));
        }
        if let Some(v) = take("createPlaylistEndpoint") {
            return Self::CreatePlaylist(read(v));
        }
        if let Some(v) = take("playlistEditorEndpoint") {
            return Self::EditPlaylistDetails(read(v));
        }
        if let Some(v) = take("deletePlaylistEndpoint") {
            return Self::DeletePlaylist(read(v));
        }
        if let Some(v) = take("playlistEditEndpoint") {
            return Self::PlaylistEdit(v);
        }
        if let Some(v) = take("shareEntityEndpoint") {
            return Self::Share(read(v));
        }
        if let Some(v) = take("feedbackEndpoint") {
            return Self::Feedback(read(v));
        }
        if take("signInEndpoint").is_some() {
            return Self::SignIn;
        }
        let name = map.keys().find(|key| key.ends_with("Endpoint") || key.ends_with("Command"));
        Self::Unknown(name.cloned().unwrap_or_else(|| "unknown endpoint".into()))
    }

    /// The song or list this would play.
    pub fn watch(&self) -> Option<&WatchEndpoint> {
        match self {
            Self::Watch(endpoint) | Self::WatchPlaylist(endpoint) => Some(endpoint),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Endpoint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Map::deserialize(deserializer).map(Self::from_map)
    }
}
