//! What the client should do on click.
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::{ButtonRenderer, Only, Renderer, Text, lenient::data};

data! {
    BrowseEndpoint {
        browse_id: String, params: Option<String>,
        /// What was chosen in a form that decides what is on the page.
        form_value: Option<String>,
    }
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
/// They do something with others that are in them, next to what only the site itself knows the use of.
const WRAPPERS: &[&str] = &["commandExecutorCommand", "executeEntityCommand"];

/// The entries, if a menu is what pops up.
fn menu_of(action: Option<Value>) -> Option<Vec<Renderer>> {
    let mut action = action?;
    serde_json::from_value(action.pointer_mut("/popup/menuPopupRenderer/items")?.take()).ok()
}

fn is_action(name: &str) -> bool {
    name.ends_with("Endpoint") || name.ends_with("Command")
}
/// A few of the names, to find out what is missing here. They tell nothing about the listener.
fn names_in<'a>(node: &'a Value, names: &mut Vec<&'a str>) {
    match node {
        Value::Array(items) => items.iter().for_each(|item| names_in(item, names)),
        Value::Object(fields) => {
            for (name, value) in fields {
                if names.len() < 14 && !name.contains("racking") && !names.contains(&name.as_str()) {
                    names.push(name);
                }
                names_in(value, names);
            }
        }
        _ => {}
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
    /// Shows another list on the same page, as filters and orders do. With what to ask for it.
    ReloadSections(String),
    Confirm(Box<Question>),
    /// What a button opens beneath itself.
    Menu(Vec<Renderer>),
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
        if let Some(v) = take("browseSectionListReloadEndpoint") {
            let token = v.pointer("/continuation/reloadContinuationData/continuation").and_then(Value::as_str);
            return token
                .map_or_else(|| Self::Unknown("browseSectionListReloadEndpoint".into()), |token| Self::ReloadSections(token.into()));
        }
        if let Some(v) = take("confirmDialogEndpoint") {
            return Self::Confirm(Box::new(read::<ConfirmDialogEndpoint>(v).content.confirm_dialog_renderer));
        }
        if let Some(items) = menu_of(take("openPopupAction")) {
            return Self::Menu(items);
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
        for wrapper in WRAPPERS {
            if let Some(v) = map.remove(*wrapper) {
                let mut found = vec![];
                Self::collect(&v, &mut found);
                let leads = |it: &Self| matches!(it, Self::ReloadSections(_) | Self::Browse(_) | Self::Search(_));
                let at = found.iter().position(leads).unwrap_or(0);
                if at < found.len() {
                    return found.swap_remove(at);
                }
                let mut names = vec![];
                names_in(&v, &mut names);
                return Self::Unknown(format!("{wrapper} ({})", names.join(", ")));
            }
        }
        let name = map.keys().find(|key| is_action(key));
        Self::Unknown(name.cloned().unwrap_or_else(|| "unknown endpoint".into()))
    }

    /// Those with a meaning here that others are wrapped around.
    fn collect(node: &Value, found: &mut Vec<Self>) {
        match node {
            Value::Array(items) => items.iter().for_each(|item| Self::collect(item, found)),
            Value::Object(fields) => {
                let mut plain = fields.clone();
                plain.retain(|name, _| is_action(name) && !WRAPPERS.contains(&name.as_str()));
                if !plain.is_empty() {
                    match Self::from_map(plain) {
                        Self::Unknown(_) => {}
                        known => return found.push(known),
                    }
                }
                fields.values().for_each(|value| Self::collect(value, found));
            }
            _ => {}
        }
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
