use std::collections::BTreeMap;

use serde_json::Value;

use crate::{
    AddToPlaylistRenderer, ChipCloudRenderer, Endpoint, MusicQueueHeaderRenderer, MusicQueueRenderer, MusicThumbnailRenderer, Only,
    PlaylistPanelRenderer, Renderer, SearchSuggestionsSectionRenderer, TabRenderer, lenient::data,
};

data! {
    GuideResponse { items: Vec<Renderer> }
    /// Of `browse` and `search`. The next page of a list comes in either of two forms.
    PageResponse {
        contents: Option<Renderer>, header: Option<Renderer>, background: Option<Only<MusicThumbnailRenderer>>,
        /// The key says which kind of list.
        continuation_contents: BTreeMap<String, ListPage>, on_response_received_actions: Vec<ReceivedAction>,
    }
    ListPage { contents: Vec<Renderer>, items: Vec<Renderer>, continuations: Vec<crate::Continuation> }
    ReceivedAction { append_continuation_items_action: Option<AppendItems> }
    AppendItems { continuation_items: Vec<Renderer> }
    SuggestionsResponse { contents: Vec<Only<SearchSuggestionsSectionRenderer>> }
    NextResponse { contents: Option<Renderer>, current_video_endpoint: Option<Endpoint>, continuation_contents: Option<NextContents> }
    NextContents { playlist_panel_continuation: Option<PlaylistPanelRenderer> }
    AddToPlaylistResponse { contents: Vec<Only<AddToPlaylistRenderer>> }
    CreatePlaylistResponse { playlist_id: String }
    PlayerResponse { playability_status: PlayabilityStatus, streaming_data: Option<StreamingData> }
    PlayabilityStatus { status: String, reason: Option<String> }
    StreamingData { adaptive_formats: Vec<AudioFormat> }
    AudioFormat {
        mime_type: String, url: Option<String>, content_length: Option<String>, approx_duration_ms: Option<String>,
        /// How far above the common target this is. Players turn louder songs down by it.
        loudness_db: Option<f64>,
        /// Not YouTube's: how much of the song the stream holds, when that is less than all of it.
        served_duration_ms: Option<String>,
    }
    ErrorResponse { error: ApiError }
    ApiError { code: u16, message: String, status: String }
}

/// One part of a list, however it was sent, and how to ask for the part after it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListPart {
    pub items: Vec<Renderer>,
    pub token: Option<String>,
}
impl ListPart {
    pub fn new(mut items: Vec<Renderer>, continuations: &[crate::Continuation]) -> Self {
        // A list can end in a node that only says how to ask for the rest
        let token = match items.pop_if(|last| matches!(last, Renderer::ContinuationItemRenderer(_))) {
            Some(Renderer::ContinuationItemRenderer(last)) => last.continuation_endpoint.continuation_command.map(|c| c.token),
            _ => continuations.first().and_then(|c| c.token()).map(Into::into),
        };
        Self { items, token }
    }
}

impl PageResponse {
    /// The words on a page of lyrics, whichever way they came.
    pub fn lyrics(&self) -> Option<String> {
        let words = match self.contents.as_ref()? {
            Renderer::ElementRenderer(element) => element.lyrics()?.plain(),
            Renderer::SectionListRenderer(list) => list.contents.iter().find_map(|section| match section {
                Renderer::MusicDescriptionShelfRenderer(shelf) => Some(shelf.description.plain()),
                _ => None,
            })?,
            _ => return None,
        };
        (!words.trim().is_empty()).then_some(words)
    }
    /// Of a continuation request.
    pub fn into_next_part(self) -> ListPart {
        let part = if let Some(page) = self.continuation_contents.into_values().next() {
            let items = if page.contents.is_empty() { page.items } else { page.contents };
            ListPart::new(items, &page.continuations)
        } else {
            let appended = self.on_response_received_actions.into_iter().find_map(|a| a.append_continuation_items_action);
            ListPart::new(appended.unwrap_or_default().continuation_items, &[])
        };
        // An empty part that leads on would be asked for forever
        if part.items.is_empty() { ListPart::default() } else { part }
    }
}

impl NextResponse {
    pub fn tabs(&self) -> &[Only<TabRenderer>] {
        match &self.contents {
            Some(Renderer::SingleColumnMusicWatchNextResultsRenderer(root)) => {
                &root.tabbed_renderer.watch_next_tabbed_results_renderer.tabs
            }
            _ => &[],
        }
    }
    pub fn queue(&self) -> Option<&MusicQueueRenderer> {
        match self.tabs().first()?.content.as_ref()? {
            Renderer::MusicQueueRenderer(queue) => Some(queue),
            _ => None,
        }
    }
    pub fn panel(&self) -> Option<&PlaylistPanelRenderer> {
        self.queue()?.content.as_deref()
    }
    pub fn queue_header(&self) -> Option<&MusicQueueHeaderRenderer> {
        self.queue()?.header.as_deref()
    }
    pub fn chips(&self) -> Option<&ChipCloudRenderer> {
        self.queue()?.sub_header_chip_cloud.as_deref()
    }
    /// The song these tabs are about.
    pub fn video_id(&self) -> Option<&str> {
        self.current_video_endpoint.as_ref()?.watch()?.video_id.as_deref()
    }
}

/// The link of a share panel.
pub fn share_url(response: &Value) -> Option<&str> {
    let panel = response.pointer("/actions/0/openPopupAction/popup/unifiedSharePanelRenderer/contents")?;
    panel
        .as_array()?
        .iter()
        .find_map(|part| part.pointer("/thirdPartyNetworkSection/copyLinkContainer/copyLinkRenderer/shortUrl")?.as_str())
}
