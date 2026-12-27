//! What to draw. A node is an object with one key naming its renderer: `{ "musicShelfRenderer": { … } }`.
use std::ops::Deref;

use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::{
    Endpoint, LikeStatus, LikeTarget,
    lenient::{data, lenient, note},
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Text {
    pub runs: Vec<Run>,
}
data! {
    Run { text: String, bold: bool, navigation_endpoint: Option<Endpoint> }
    Icon { icon_type: String }
    Thumbnail { url: String, width: Option<f64>, height: Option<f64> }
    ThumbnailList { thumbnails: Vec<Thumbnail> }
    Accessibility { accessibility_data: AccessibilityData }
    AccessibilityData { label: String }

    // What the phone apps get in place of some renderers
    NewElement { r#type: ElementType }
    ElementType { component_type: ComponentType }
    ComponentType { model: ElementModel }
    ElementModel { timed_lyrics_model: Option<TimedLyricsModel> }
    TimedLyricsModel { lyrics_data: LyricsData }
    LyricsData { timed_lyrics_data: Vec<LyricLine>, source_message: Option<String> }
    LyricLine { lyric_line: String, cue_range: Option<CueRange> }
    CueRange { start_time_milliseconds: String, end_time_milliseconds: String }
}

impl LyricsData {
    pub fn is_timed(&self) -> bool {
        self.timed_lyrics_data.iter().any(|line| line.start().is_some())
    }
    /// Without times. Pauses are empty lines.
    pub fn plain(&self) -> String {
        self.timed_lyrics_data.iter().map(LyricLine::words).collect::<Vec<_>>().join("\n")
    }
}
impl LyricLine {
    /// Seconds into the song.
    pub fn start(&self) -> Option<f64> {
        Some(self.cue_range.as_ref()?.start_time_milliseconds.parse::<f64>().ok()? / 1000.)
    }
    /// Empty where nobody sings, which the format marks with a note.
    pub fn words(&self) -> &str {
        let words = self.lyric_line.trim();
        if words == "♪" { "" } else { words }
    }
}

impl Text {
    pub fn plain(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|run| run.text.is_empty())
    }
}
impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self { runs: vec![Run { text: text.into(), ..Run::default() }] }
    }
}
impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct Raw {
            #[serde(deserialize_with = "lenient")]
            simple_text: Option<String>,
            #[serde(deserialize_with = "lenient")]
            runs: Vec<Run>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(raw.simple_text.map_or(Self { runs: raw.runs }, |text| text.as_str().into()))
    }
}

impl ElementRenderer {
    pub fn lyrics(&self) -> Option<&LyricsData> {
        self.new_element.r#type.component_type.model.timed_lyrics_model.as_ref().map(|model| &model.lyrics_data)
    }
}

impl ThumbnailList {
    /// The smallest picture at least this wide, or the largest there is.
    pub fn at_least(&self, width: f64) -> Option<&str> {
        let wide = self.thumbnails.iter().find(|t| t.width.unwrap_or(0.) >= width);
        wide.or(self.thumbnails.last()).map(|t| t.url.as_str())
    }
}

/// The key a renderer is found under.
pub trait Keyed {
    const KEY: &'static str;
}

/// A node that can only be one renderer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Only<T>(pub T);
impl<T> Deref for Only<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<'de, T: Keyed + DeserializeOwned> Deserialize<'de> for Only<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut map = Map::<String, Value>::deserialize(deserializer)?;
        let value = map.remove(T::KEY).ok_or_else(|| serde::de::Error::missing_field(T::KEY))?;
        T::deserialize(value).map(Self).map_err(serde::de::Error::custom)
    }
}

macro_rules! renderers {
    ($($(#[$meta:meta])* $name:ident = $key:literal { $($(#[$field_meta:meta])* $field:ident: $type:ty),* $(,)? })*) => {
        data! { $($(#[$meta])* $name { $($(#[$field_meta])* $field: $type),* })* }
        $(impl Keyed for $name { const KEY: &'static str = $key; })*

        #[derive(Debug, Clone, PartialEq)]
        pub enum Renderer {
            $($name(Box<$name>),)*
            /// Its key: drawn as a labelled box, so gaps are visible rather than silent.
            Unknown(String),
        }
        impl Renderer {
            pub const KNOWN: &[&str] = &[$($key),*];
            pub fn key(&self) -> &str {
                match self {
                    $(Self::$name(_) => $key,)*
                    Self::Unknown(key) => key,
                }
            }
            fn read(key: String, value: Value) -> Self {
                match key.as_str() {
                    $($key => match Box::<$name>::deserialize(value) {
                        Ok(data) => Self::$name(data),
                        Err(error) => {
                            note(format!("{key}: {error}"));
                            Self::Unknown(key)
                        }
                    },)*
                    _ => {
                        note(format!("unknown renderer {key}"));
                        Self::Unknown(key)
                    }
                }
            }
        }
    };
}

renderers! {
    // Page roots
    SingleColumnBrowseResultsRenderer = "singleColumnBrowseResultsRenderer" { tabs: Vec<Only<TabRenderer>> }
    TwoColumnBrowseResultsRenderer = "twoColumnBrowseResultsRenderer" { tabs: Vec<Only<TabRenderer>>, secondary_contents: Option<Renderer> }
    TabbedSearchResultsRenderer = "tabbedSearchResultsRenderer" { tabs: Vec<Only<TabRenderer>> }
    TabRenderer = "tabRenderer" { title: Option<String>, selected: bool, unselectable: bool, endpoint: Option<Endpoint>, content: Option<Renderer> }

    // Containers
    SectionListRenderer = "sectionListRenderer" { contents: Vec<Renderer>, header: Option<Renderer>, continuations: Vec<Continuation> }
    MusicCarouselShelfRenderer = "musicCarouselShelfRenderer" {
        header: Option<Only<MusicCarouselShelfBasicHeaderRenderer>>, contents: Vec<Renderer>,
        /// A numeric string.
        num_items_per_column: Option<String>,
    }
    MusicCarouselShelfBasicHeaderRenderer = "musicCarouselShelfBasicHeaderRenderer" {
        thumbnail: Option<Only<MusicThumbnailRenderer>>, title: Text, strapline: Option<Text>, more_content_button: Option<Only<ButtonRenderer>>,
    }
    MusicShelfRenderer = "musicShelfRenderer" {
        title: Option<Text>, subheaders: Vec<Renderer>, contents: Vec<Renderer>, bottom_text: Option<Text>, bottom_endpoint: Option<Endpoint>, continuations: Vec<Continuation>,
    }
    MusicPlaylistShelfRenderer = "musicPlaylistShelfRenderer" {
        playlist_id: String, contents: Vec<Renderer>, header: Option<Renderer>, continuations: Vec<Continuation>,
    }
    /// Last in a list that has more pages.
    ContinuationItemRenderer = "continuationItemRenderer" { continuation_endpoint: ContinuationEndpoint }
    ItemSectionRenderer = "itemSectionRenderer" { contents: Vec<Renderer> }
    GridRenderer = "gridRenderer" { header: Option<Renderer>, items: Vec<Renderer>, item_size: Option<String>, continuations: Vec<Continuation> }
    GridHeaderRenderer = "gridHeaderRenderer" { title: Text }
    ChipCloudRenderer = "chipCloudRenderer" { chips: Vec<Only<ChipCloudChipRenderer>> }
    MusicSideAlignedItemRenderer = "musicSideAlignedItemRenderer" { start_items: Vec<Renderer>, end_items: Vec<Renderer> }
    MusicSortFilterButtonRenderer = "musicSortFilterButtonRenderer" {
        title: Text, menu: Only<MusicMultiSelectMenuRenderer>, accessibility: Option<Accessibility>,
    }
    MusicMultiSelectMenuRenderer = "musicMultiSelectMenuRenderer" { options: Vec<Renderer> }
    MusicMenuItemDividerRenderer = "musicMenuItemDividerRenderer" {}
    MusicMultiSelectMenuItemRenderer = "musicMultiSelectMenuItemRenderer" { title: Text, selected_command: Option<Endpoint> }
    SortFilterSubMenuRenderer = "sortFilterSubMenuRenderer" { sub_menu_items: Vec<SubMenuItem>, accessibility: Option<Accessibility> }
    MusicShelfDividerRenderer = "musicShelfDividerRenderer" {}

    // Items
    ChipCloudChipRenderer = "chipCloudChipRenderer" {
        text: Option<Text>, is_selected: bool, icon: Option<Icon>, navigation_endpoint: Option<Endpoint>, on_deselected_command: Option<Endpoint>,
    }
    MusicTwoRowItemRenderer = "musicTwoRowItemRenderer" {
        thumbnail_renderer: Option<Only<MusicThumbnailRenderer>>, aspect_ratio: Option<String>, title: Text, subtitle: Option<Text>,
        subtitle_badges: Vec<Renderer>, navigation_endpoint: Option<Endpoint>,
        thumbnail_overlay: Option<Only<MusicItemThumbnailOverlayRenderer>>, menu: Option<Only<MenuRenderer>>,
    }
    MusicResponsiveListItemRenderer = "musicResponsiveListItemRenderer" {
        thumbnail: Option<Only<MusicThumbnailRenderer>>, overlay: Option<Only<MusicItemThumbnailOverlayRenderer>>, index: Option<Text>,
        custom_index_column: Option<Only<MusicCustomIndexColumnRenderer>>,
        flex_columns: Vec<Only<MusicResponsiveListItemFlexColumnRenderer>>, fixed_columns: Vec<Only<MusicResponsiveListItemFixedColumnRenderer>>,
        badges: Vec<Renderer>, playlist_item_data: Option<PlaylistItemData>, flex_column_display_style: Option<String>, item_height: Option<String>,
        menu: Option<Only<MenuRenderer>>, navigation_endpoint: Option<Endpoint>,
    }
    MusicResponsiveListItemFlexColumnRenderer = "musicResponsiveListItemFlexColumnRenderer" { text: Option<Text> }
    MusicResponsiveListItemFixedColumnRenderer = "musicResponsiveListItemFixedColumnRenderer" { text: Option<Text> }
    /// The place in a chart, and where it moved since.
    MusicCustomIndexColumnRenderer = "musicCustomIndexColumnRenderer" { text: Text, icon: Option<Icon>, icon_color_style: Option<String> }
    /// An episode of a podcast.
    MusicMultiRowListItemRenderer = "musicMultiRowListItemRenderer" {
        thumbnail: Option<Only<MusicThumbnailRenderer>>, overlay: Option<Only<MusicItemThumbnailOverlayRenderer>>, title: Text,
        second_title: Option<Text>, subtitle: Option<Text>, description: Option<Text>, on_tap: Option<Endpoint>,
        menu: Option<Only<MenuRenderer>>, playback_progress: Option<Only<MusicPlaybackProgressRenderer>>,
    }
    MusicPlaybackProgressRenderer = "musicPlaybackProgressRenderer" { playback_progress_percentage: f64, playback_progress_text: Option<Text> }
    MusicCardShelfRenderer = "musicCardShelfRenderer" {
        thumbnail: Option<Only<MusicThumbnailRenderer>>, title: Text, subtitle: Option<Text>, contents: Vec<Renderer>,
        buttons: Vec<Only<ButtonRenderer>>, on_tap: Option<Endpoint>, menu: Option<Only<MenuRenderer>>,
    }
    MusicNavigationButtonRenderer = "musicNavigationButtonRenderer" {
        button_text: Text, solid: Option<Solid>, icon_style: Option<IconStyle>, click_command: Option<Endpoint>,
    }

    // Headers and text
    MusicResponsiveHeaderRenderer = "musicResponsiveHeaderRenderer" {
        thumbnail: Option<Only<MusicThumbnailRenderer>>, title: Text, subtitle: Option<Text>, second_subtitle: Option<Text>,
        strapline_text_one: Option<Text>, strapline_thumbnail: Option<Only<MusicThumbnailRenderer>>, subtitle_badge: Vec<Renderer>,
        progress: Option<Only<MusicPlaybackProgressRenderer>>, description: Option<Only<MusicDescriptionShelfRenderer>>, buttons: Vec<Renderer>, facepile: Option<Facepile>,
    }
    MusicHeaderRenderer = "musicHeaderRenderer" { title: Text }
    MusicImmersiveHeaderRenderer = "musicImmersiveHeaderRenderer" {
        title: Text, description: Option<Text>, thumbnail: Option<Only<MusicThumbnailRenderer>>, play_button: Option<Renderer>,
        start_radio_button: Option<Renderer>, monthly_listener_count: Option<Text>, subscription_button: Option<Renderer>, menu: Option<Only<MenuRenderer>>,
        share_endpoint: Option<Endpoint>,
    }
    /// Of a channel that isn't an artist's.
    MusicVisualHeaderRenderer = "musicVisualHeaderRenderer" {
        title: Text, thumbnail: Option<Only<MusicThumbnailRenderer>>, foreground_thumbnail: Option<Only<MusicThumbnailRenderer>>,
        subscription_button: Option<Renderer>, menu: Option<Only<MenuRenderer>>,
    }
    MusicDescriptionShelfRenderer = "musicDescriptionShelfRenderer" {
        header: Option<Text>, subheader: Option<Text>, description: Text, footer: Option<Text>, shelf_style: Option<String>,
        /// 0 means never collapse; lyrics use it.
        max_collapsed_lines: Option<u32>,
    }
    /// Only its timed lyrics are understood.
    ElementRenderer = "elementRenderer" { new_element: NewElement }
    MusicTastebuilderShelfRenderer = "musicTastebuilderShelfRenderer" { primary_text: Text, secondary_text: Option<Text>, action_button: Option<Only<ButtonRenderer>> }
    MessageRenderer = "messageRenderer" { text: Option<Text>, subtext: Option<Renderer>, button: Option<Only<ButtonRenderer>> }
    MessageSubtextRenderer = "messageSubtextRenderer" { text: Text }

    // Atoms
    MusicThumbnailRenderer = "musicThumbnailRenderer" { thumbnail: ThumbnailList, thumbnail_crop: Option<String>, thumbnail_scale: Option<String>, on_tap: Option<Endpoint> }
    MusicItemThumbnailOverlayRenderer = "musicItemThumbnailOverlayRenderer" { content: Option<Only<MusicPlayButtonRenderer>>, content_position: Option<String> }
    MusicPlayButtonRenderer = "musicPlayButtonRenderer" {
        play_navigation_endpoint: Option<Endpoint>, accessibility_play_data: Option<Accessibility>, accessibility_pause_data: Option<Accessibility>,
    }
    MusicInlineBadgeRenderer = "musicInlineBadgeRenderer" { icon: Icon, accessibility_data: Option<Accessibility> }
    LiveBadgeRenderer = "liveBadgeRenderer" { label: Text }
    TextBadgeRenderer = "textBadgeRenderer" { label: Text, background_color: Option<u32>, text_color: Option<u32> }
    ButtonRenderer = "buttonRenderer" {
        style: Option<String>, text: Option<Text>, icon: Option<Icon>, is_disabled: bool, navigation_endpoint: Option<Endpoint>,
        service_endpoint: Option<Endpoint>, command: Option<Endpoint>,
        /// What it is called if it has no text.
        accessibility_data: Option<Accessibility>,
    }
    ToggleButtonRenderer = "toggleButtonRenderer" {
        is_toggled: bool, default_icon: Option<Icon>, toggled_icon: Option<Icon>, default_text: Option<Text>, toggled_text: Option<Text>,
        default_navigation_endpoint: Option<Endpoint>, default_service_endpoint: Option<Endpoint>, toggled_service_endpoint: Option<Endpoint>,
        /// What it is called if it has no text.
        default_tooltip: Option<String>, toggled_tooltip: Option<String>,
    }
    LikeButtonRenderer = "likeButtonRenderer" {
        target: LikeTarget, like_status: LikeStatus,
        /// Signed in: one per status.
        service_endpoints: Vec<Endpoint>,
        /// Signed out: both open a prompt.
        like_command: Option<Endpoint>, dislike_navigation_endpoint: Option<Endpoint>,
    }
    SubscribeButtonRenderer = "subscribeButtonRenderer" {
        subscribed: bool, subscribed_button_text: Option<Text>, unsubscribed_button_text: Option<Text>, subscriber_count_text: Option<Text>,
        service_endpoints: Vec<Endpoint>, sign_in_endpoint: Option<Endpoint>,
    }

    // Menus
    MenuRenderer = "menuRenderer" { items: Vec<Renderer>, top_level_buttons: Vec<Renderer> }
    MenuNavigationItemRenderer = "menuNavigationItemRenderer" { text: Text, icon: Option<Icon>, navigation_endpoint: Option<Endpoint> }
    MenuServiceItemRenderer = "menuServiceItemRenderer" { text: Text, icon: Option<Icon>, service_endpoint: Option<Endpoint> }
    MenuServiceItemDownloadRenderer = "menuServiceItemDownloadRenderer" {}
    ToggleMenuServiceItemRenderer = "toggleMenuServiceItemRenderer" {
        default_text: Text, default_icon: Option<Icon>, default_service_endpoint: Option<Endpoint>,
        toggled_text: Option<Text>, toggled_icon: Option<Icon>, toggled_service_endpoint: Option<Endpoint>, is_toggled: bool,
    }

    // Sidebar
    GuideSectionRenderer = "guideSectionRenderer" { items: Vec<Only<GuideEntryRenderer>>, header: Option<Only<GuideSectionButtonListHeaderRenderer>> }
    GuideSectionButtonListHeaderRenderer = "guideSectionButtonListHeaderRenderer" { buttons: Vec<Only<ButtonRenderer>> }
    GuideEntryRenderer = "guideEntryRenderer" {
        navigation_endpoint: Option<Endpoint>, formatted_title: Text, icon: Option<Icon>, is_primary: bool, formatted_subtitle: Option<Text>,
        subtitle_badges: Vec<Renderer>, mouse_over_button: Option<Only<MusicPlayButtonRenderer>>,
    }
    GuideSigninPromoRenderer = "guideSigninPromoRenderer" { descriptive_text: Text, sign_in_button: Option<Only<ButtonRenderer>> }

    // Search suggestions
    SearchSuggestionsSectionRenderer = "searchSuggestionsSectionRenderer" { contents: Vec<Renderer> }
    SearchSuggestionRenderer = "searchSuggestionRenderer" { suggestion: Text, navigation_endpoint: Option<Endpoint> }

    // Player page
    SingleColumnMusicWatchNextResultsRenderer = "singleColumnMusicWatchNextResultsRenderer" { tabbed_renderer: TabbedRenderer }
    MusicQueueRenderer = "musicQueueRenderer" {
        content: Option<Only<PlaylistPanelRenderer>>, header: Option<Only<MusicQueueHeaderRenderer>>, sub_header_chip_cloud: Option<Only<ChipCloudRenderer>>,
    }
    MusicQueueHeaderRenderer = "musicQueueHeaderRenderer" { title: Text, subtitle: Option<Text>, buttons: Vec<Only<ChipCloudChipRenderer>> }
    PlaylistPanelRenderer = "playlistPanelRenderer" {
        playlist_id: Option<String>, is_infinite: bool, contents: Vec<Renderer>, continuations: Vec<Continuation>,
    }
    /// Ends a finite queue: what Autoplay continues with.
    AutomixPreviewVideoRenderer = "automixPreviewVideoRenderer" { content: AutomixContent }
    PlaylistPanelVideoRenderer = "playlistPanelVideoRenderer" {
        video_id: String, title: Text, long_byline_text: Option<Text>, short_byline_text: Option<Text>, thumbnail: ThumbnailList,
        length_text: Option<Text>, selected: bool, navigation_endpoint: Option<Endpoint>, menu: Option<Only<MenuRenderer>>, badges: Vec<Renderer>,
    }

    // Dialogs
    /// The credits of a song.
    DismissableDialogRenderer = "dismissableDialogRenderer" {
        title: String, sections: Vec<Only<DismissableDialogContentSectionRenderer>>, metadata: Option<Only<MusicMultiRowListItemRenderer>>,
    }
    DismissableDialogContentSectionRenderer = "dismissableDialogContentSectionRenderer" { title: Text, subtitle: Option<Text> }
    AddToPlaylistRenderer = "addToPlaylistRenderer" { playlists: Vec<Only<PlaylistAddToOptionRenderer>> }
    PlaylistAddToOptionRenderer = "playlistAddToOptionRenderer" {
        playlist_id: String, title: Text, short_byline_text: Option<Text>, thumbnail: Option<ThumbnailList>, contains_selected_videos: String,
    }
}

data! {
    Continuation { next_continuation_data: Option<ContinuationToken>, next_radio_continuation_data: Option<ContinuationToken> }
    ContinuationToken { continuation: String }
    ContinuationEndpoint { continuation_command: Option<ContinuationCommand>, command_executor_command: Option<ContinuationCommands> }
    ContinuationCommands { commands: Vec<ContinuationEndpoint> }
    ContinuationCommand { token: String }
    SubMenuItem { title: String, selected: bool, navigation_endpoint: Option<Endpoint> }
    PlaylistItemData { video_id: String }
    /// ARGB.
    Solid { left_stripe_color: u32 }
    IconStyle { icon: Icon }
    Facepile { avatar_stack_view_model: AvatarStack }
    AvatarStack { text: Option<AvatarText>, avatars: Vec<Avatar> }
    Avatar { avatar_view_model: AvatarViewModel }
    AvatarViewModel { image: AvatarImage }
    AvatarImage { sources: Vec<AvatarSource> }
    AvatarSource { url: String }
    AvatarText { content: String }
    TabbedRenderer { watch_next_tabbed_results_renderer: WatchNextTabs }
    WatchNextTabs { tabs: Vec<Only<TabRenderer>> }
    AutomixContent { automix_playlist_video_renderer: AutomixPlaylist }
    AutomixPlaylist { navigation_endpoint: Option<Endpoint> }
}

impl ContinuationEndpoint {
    /// Sometimes one of several commands.
    pub fn into_token(self) -> Option<String> {
        let own = self.continuation_command.map(|command| command.token);
        own.or_else(|| self.command_executor_command?.commands.into_iter().find_map(Self::into_token))
    }
}
impl Continuation {
    pub fn token(&self) -> Option<&str> {
        let data = self.next_radio_continuation_data.as_ref().or(self.next_continuation_data.as_ref());
        data.map(|data| data.continuation.as_str())
    }
}

impl<'de> Deserialize<'de> for Renderer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = Map::<String, Value>::deserialize(deserializer)?;
        let (key, mut value) = map.into_iter().next().ok_or_else(|| serde::de::Error::custom("an empty node"))?;
        // The listener's own playlists have the usual header in here, next to a form that we have our own for
        if key == "musicEditablePlaylistDetailHeaderRenderer"
            && let Some(header) = value.get_mut("header").map(Value::take)
        {
            return Self::deserialize(header).map_err(serde::de::Error::custom);
        }
        Ok(Self::read(key, value))
    }
}

impl ButtonRenderer {
    pub fn action(&self) -> Option<&Endpoint> {
        self.navigation_endpoint.as_ref().or(self.service_endpoint.as_ref()).or(self.command.as_ref())
    }
}
